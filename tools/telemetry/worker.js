const models = new Set([
    "aquaero", "high flow USB / MPS", "farbwerk", "aquastream ULTIMATE",
    "VISION", "QUADRO", "D5 NEXT", "farbwerk 360", "OCTO", "high flow NEXT",
    "LEAKSHIELD", "aquaero 4", "aquastream XT", "poweradjust 3", "other", "unknown",
]);

const distros = new Set([
    "almalinux", "alpine", "arch", "archarm", "archcraft", "arcolinux", "artix",
    "aurora", "bazzite", "bluefin", "cachyos", "centos", "chimeraos", "debian",
    "elementary", "endeavouros", "fedora", "garuda", "gentoo", "kali", "linuxmint",
    "manjaro", "neon", "nixos", "nobara", "opensuse", "opensuse-leap", "opensuse-slowroll",
    "opensuse-tumbleweed", "pika", "pop", "rhel", "rocky", "solus", "steamos",
    "ubuntu", "void", "zorin", "other", "unknown",
]);

const desktops = new Set([
    "KDE Plasma", "GNOME", "Cinnamon", "Xfce", "MATE", "LXQt", "LXDE", "Budgie",
    "COSMIC", "Pantheon", "Hyprland", "Sway", "i3", "niri", "other", "unknown",
]);

function version(value) {
    return typeof value === "string" && /^(?:unknown|[0-9]{1,4}(?:\.[0-9]{1,4}){0,2})$/.test(value);
}

function valid(data) {
    return data !== null && typeof data === "object" && Object.keys(data).length === 9
        && Array.isArray(data.models) && data.models.length <= models.size
        && data.models.every(model => models.has(model))
        && new Set(data.models).size === data.models.length
        && distros.has(data.distro) && version(data.distro_version)
        && desktops.has(data.desktop) && version(data.desktop_version)
        && version(data.kernel) && version(data.coldplate)
        && ["appimage", "flatpak", "other"].includes(data.package)
        && ["wayland", "x11", "unknown"].includes(data.session);
}

function monday() {
    const date = new Date();
    date.setUTCDate(date.getUTCDate() - (date.getUTCDay() + 6) % 7);
    return date.toISOString().slice(0, 10);
}

async function count(db, data) {
    const week = monday();
    const increment = db.prepare(
        "INSERT INTO weekly (week, category, name, version, reports) VALUES (?, ?, ?, ?, 1) " +
        "ON CONFLICT (week, category, name, version) DO UPDATE SET reports = reports + 1"
    );
    const hardware = data.models.length ? data.models : ["none"];
    await db.batch([
        ...hardware.map(name => increment.bind(week, "hardware", name, "")),
        increment.bind(week, "distro", data.distro, data.distro_version),
        increment.bind(week, "desktop", data.desktop, data.desktop_version),
        increment.bind(week, "kernel", "Linux", data.kernel),
        increment.bind(week, "coldplate", "Coldplate", data.coldplate),
        increment.bind(week, "package", data.package, ""),
        increment.bind(week, "session", data.session, ""),
        db.prepare("DELETE FROM weekly WHERE week < date(?, '-357 days')").bind(week),
    ]);
}

function reply(status) {
    return new Response(null, { status, headers: { "Cache-Control": "no-store" } });
}

async function readReport(request) {
    const bytes = new Uint8Array(1024);
    if (!request.body || Number(request.headers.get("content-length")) > bytes.length) {
        return reply(413);
    }
    const reader = request.body.getReader();
    let length = 0;
    while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        if (length + value.length > bytes.length) {
            await reader.cancel();
            return reply(413);
        }
        bytes.set(value, length);
        length += value.length;
    }
    const data = JSON.parse(new TextDecoder().decode(bytes.subarray(0, length)));
    return valid(data) ? data : reply(400);
}

export default {
    async fetch(request, env) {
        const url = new URL(request.url);
        if (url.protocol !== "https:") return reply(400);
        if (url.search || !["/v1", "/v1/check"].includes(url.pathname)) return reply(404);
        if (request.method !== "POST") return reply(405);
        if (request.headers.get("content-type")?.split(";")[0].trim() !== "application/json"
            || request.headers.has("content-encoding")) return reply(415);
        let data;
        try {
            data = await readReport(request);
        } catch {
            return reply(400);
        }
        if (data instanceof Response) return data;

        try {
            if (url.pathname === "/v1/check") {
                await env.DB.prepare("SELECT week, category, name, version, reports FROM weekly LIMIT 0").run();
            } else {
                await count(env.DB, data);
            }
            return reply(204);
        } catch {
            return reply(503);
        }
    },
};
