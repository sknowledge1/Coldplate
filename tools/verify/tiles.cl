__kernel void compare(__global const uint *a, __global const uint *b,
                      __global uint *out, uint width, uint height, uint step) {
    uint id = get_group_id(0), lane = get_local_id(0);
    uint stride = (width + step - 1) / step;
    uint x = (id % stride) * step;
    uint y = (id / stride) * step;
    uint changes = 0;
    for (uint i = lane; i < step * step; i += 64) {
        uint col = x + i % step;
        uint row = y + i / step;
        if (col < width && row < height) {
            uint p = row * width + col;
            changes |= (a[p] != b[p]) | ((b[p] != b[0]) << 1);
        }
    }
    __local uint partial[64];
    partial[lane] = changes;
    for (uint n = 32; n; n >>= 1) {
        barrier(CLK_LOCAL_MEM_FENCE);
        if (lane < n) partial[lane] |= partial[lane + n];
    }
    if (!lane) out[id] = 4u * id + partial[0];
}
