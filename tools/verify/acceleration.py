import ctypes as c
import fcntl
import json
import os
import shutil
import subprocess
import time
from contextlib import ExitStack

import proof

P, I, U, Z, FLAGS = c.c_void_p, c.c_int, c.c_uint, c.c_size_t, c.c_uint64
ref = c.byref
CL_DEVICE_TYPE_GPU, CL_DEVICE_NAME = 4, 0x102B
CL_MEM_WRITE_ONLY, CL_MEM_READ_ONLY, CL_MEM_COPY_HOST_PTR = 2, 4, 32
UNAVAILABLE = (OSError, RuntimeError, AttributeError, subprocess.SubprocessError, ValueError, KeyError)


def admission():
    row = subprocess.check_output(
        [
            "nvidia-smi",
            "--query-gpu=name,utilization.gpu,memory.free,temperature.gpu,power.draw",
            "--format=csv,noheader,nounits",
        ],
        text=True,
        timeout=4,
    ).strip()
    name, load, free, temp, watts = row.split(", ")
    if not (
        0 <= float(load) <= 10 and float(free) >= 4096 and 0 < float(temp) < 70 and 0 <= float(watts) < 120
    ):
        raise RuntimeError("GPU busy or warm")
    return name.encode()


def binding():
    lib = c.CDLL("libOpenCL.so.1")

    def bind(name, args, result=I, allowed=()):
        function = getattr(lib, "cl" + name)
        function.argtypes, function.restype = args, result

        def call(*values):
            value = function(*values)
            if (result == I and value != 0 and value not in allowed) or (result == P and not value):
                raise RuntimeError(f"OpenCL {name} failed ({value})")
            return value

        return call

    return bind


def device(bind, expected):
    platforms, devices = (P * 32)(), (P * 32)()
    count = U()
    bind("GetPlatformIDs", [U, P, P])(len(platforms), platforms, ref(count))
    matches = []
    for platform in platforms[: count.value]:
        found = U()
        status = bind("GetDeviceIDs", [P, FLAGS, U, P, P], allowed=(-1,))
        if status(platform, CL_DEVICE_TYPE_GPU, len(devices), devices, ref(found)) == -1:
            continue
        for item in devices[: found.value]:
            name = c.create_string_buffer(256)
            bind("GetDeviceInfo", [P, U, Z, P, P])(item, CL_DEVICE_NAME, len(name), name, None)
            if name.value == expected:
                matches.append(item)
    if len(matches) != 1:
        raise RuntimeError("No unique OpenCL match for the idle GPU")
    return P(matches[0])


class Card:
    def __init__(self, stack, name):
        self.stack = stack
        self.bind = bind = binding()
        self.dev = device(bind, name)
        self.context = bind("CreateContext", [P, U, P, P, P, P], P)(None, 1, ref(self.dev), None, None, None)
        stack.callback(bind("ReleaseContext", [P]), self.context)
        self.queue = bind("CreateCommandQueue", [P, P, FLAGS, P], P)(self.context, self.dev, 0, None)
        stack.callback(bind("ReleaseCommandQueue", [P]), self.queue)
        self.allocate = bind("CreateBuffer", [P, FLAGS, Z, P, P], P)
        self.release = bind("ReleaseMemObject", [P])
        self.buffers = ExitStack()
        self.stack.callback(self.buffers.close)
        self.capacity = (0, 0)
        self.write = bind("EnqueueWriteBuffer", [P, P, U, Z, Z, P, U, P, P])
        self.download = bind("EnqueueReadBuffer", [P, P, U, Z, Z, P, U, P, P])
        self.argument = bind("SetKernelArg", [P, U, Z, P])
        self.enqueue = bind("EnqueueNDRangeKernel", [P, P, U, P, P, P, U, P, P])

    def program(self, source):
        text = c.c_char_p(source)
        program = self.bind("CreateProgramWithSource", [P, U, P, P, P], P)(
            self.context, 1, ref(text), None, None
        )
        self.stack.callback(self.bind("ReleaseProgram", [P]), program)
        self.bind("BuildProgram", [P, U, P, P, P, P])(program, 1, ref(self.dev), None, None, None)
        kernel = self.bind("CreateKernel", [P, c.c_char_p, P], P)(program, b"compare", None)
        self.stack.callback(self.bind("ReleaseKernel", [P]), kernel)
        return kernel

    def upload(self, data, stack):
        if not isinstance(data, bytes) or not data:
            raise ValueError("Expected a nonempty byte string")
        buffer = P(
            self.allocate(self.context, CL_MEM_READ_ONLY | CL_MEM_COPY_HOST_PTR, len(data), data, None)
        )
        stack.callback(self.release, buffer)
        return buffer

    def read(self, buffer, output):
        self.download(self.queue, buffer, 1, 0, c.sizeof(output), output, 0, None, None)

    def tiles(self, kernel, left, right, width, height, step):
        count = ((width + step - 1) // step) * ((height + step - 1) // step)
        result = (U * count)()
        if len(left) != 4 * width * height or len(right) != len(left):
            raise ValueError("Invalid RGBA buffer")
        if len(left) > self.capacity[0] or count > self.capacity[1]:
            self.buffers.close()
            self.capacity = (0, 0)

            def buffer(flags, size):
                obj = P(self.allocate(self.context, flags, size, None, None))
                self.buffers.callback(self.release, obj)
                return obj

            self.inputs = buffer(CL_MEM_READ_ONLY, len(left)), buffer(CL_MEM_READ_ONLY, len(right))
            self.output = buffer(CL_MEM_WRITE_ONLY, c.sizeof(result))
            self.capacity = len(left), count
        for obj, data in zip(self.inputs, (left, right), strict=True):
            self.write(self.queue, obj, 1, 0, len(data), data, 0, None, None)
        for index, arg in enumerate((*self.inputs, self.output, U(width), U(height), U(step))):
            self.argument(kernel, index, c.sizeof(arg), ref(arg))
        self.enqueue(self.queue, kernel, 1, None, ref(Z(count * 64)), ref(Z(64)), 0, None, None)
        self.read(self.output, result)
        return result


class Session:
    def __init__(self, mode):
        self.mode = mode
        self.stack = ExitStack()
        self.card = None
        self.epoch = None
        self.revision = None
        self.last = -10
        self.reason = None
        self.home = None

    def check(self):
        if os.getenv("COLDPLATE_GPU") == "0":
            raise RuntimeError("GPU disabled")
        if self.home:
            if (self.home / "customer_uses/gpu/OFF").exists():
                raise RuntimeError("GPU disabled")
            campaign = self.home.parent / "tools/streams/campaign"
            if campaign.is_dir():
                if (campaign / "STOP").exists():
                    raise RuntimeError("Campaign stopped")
                path = campaign / "state.json"
                info = path.stat()
                revision = (info.st_ino, info.st_ctime_ns, info.st_size)
                if revision != self.revision:
                    state = json.loads(path.read_text())
                    if state["status"] != "running":
                        raise RuntimeError("Campaign stopped")
                    if self.epoch is not None and state["epoch"] != self.epoch:
                        raise RuntimeError("Campaign changed")
                    self.epoch = state["epoch"]
                    self.revision = revision
                if time.monotonic() - self.last >= 1 and shutil.disk_usage(self.home).free < 30 * 1024**3:
                    raise RuntimeError("Less than 30 GiB free")
        if time.monotonic() - self.last >= 1:
            self.name = admission()
            self.last = time.monotonic()

    def __enter__(self):
        if self.mode == "cpu":
            return self
        try:
            home = proof.home()
            self.home = home.parent if home else None
            self.check()
            directory = self.home / "customer_uses/gpu" if self.home else None
            if directory and directory.is_dir():
                gate = self.stack.enter_context((directory / "gpu.lock").open("a"))
                fcntl.flock(gate, fcntl.LOCK_EX | fcntl.LOCK_NB)
            self.card = Card(self.stack, self.name)
        except UNAVAILABLE as error:
            self.disable(error)
        except BaseException:
            self.stack.close()
            raise
        return self

    def disable(self, error):
        self.reason = str(error) or type(error).__name__
        self.card = None
        self.stack.close()
        if self.mode == "gpu":
            raise RuntimeError(f"GPU required: {self.reason}") from error

    def __exit__(self, *args):
        self.stack.close()
        self.card = None
