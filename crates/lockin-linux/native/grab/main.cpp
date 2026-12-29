// lockin-grab — Per-window Hyprland toplevel capture helper for Lock-In v2.
//
// Captures a single Hyprland window by hex address using `hyprland-toplevel-export-v1`
// (without cursor overlay), rejects black/blank frames, optionally downscales huge
// windows, tears down the Wayland screenshare session cleanly via `wl_display_roundtrip`
// BEFORE exiting (preventing compositor races on window close), and writes binary P6 PPM
// to stdout.
//
// Exit codes:
//   0 — success (P6 PPM written to stdout)
//   2 — captured frame was black / blank (mean luma < 8.0)
//   3 — invalid arguments or window handle
//   4 — failed to connect to Wayland or missing hyprland_toplevel_export_manager_v1
//   5 — capture failed or timed out

#include <wayland-client.h>

#include "proto/hyprland-toplevel-export-v1-client-protocol.h"

#include <algorithm>
#include <cerrno>
#include <chrono>
#include <climits>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <poll.h>
#include <string>
#include <sys/mman.h>
#include <unistd.h>
#include <vector>

namespace {

struct Client {
    wl_display *display = nullptr;
    wl_registry *registry = nullptr;
    wl_shm *shm = nullptr;
    hyprland_toplevel_export_manager_v1 *mgr = nullptr;
};

struct ShmBuf {
    int fd = -1;
    void *mem = nullptr;
    size_t size = 0;
    wl_shm_pool *pool = nullptr;
    wl_buffer *buffer = nullptr;

    ~ShmBuf() { reset(); }

    void reset() {
        if (buffer != nullptr) {
            wl_buffer_destroy(buffer);
            buffer = nullptr;
        }
        if (pool != nullptr) {
            wl_shm_pool_destroy(pool);
            pool = nullptr;
        }
        if (mem != nullptr && mem != MAP_FAILED) {
            munmap(mem, size);
            mem = nullptr;
        }
        if (fd >= 0) {
            close(fd);
            fd = -1;
        }
    }
};

struct Snap {
    Client *client = nullptr;
    bool done = false;
    bool failed = false;
    bool y_invert = false;
    bool has_buffer = false;
    uint32_t format = 0;
    uint32_t width = 0;
    uint32_t height = 0;
    uint32_t stride = 0;
    ShmBuf shm;
    hyprland_toplevel_export_frame_v1 *frame = nullptr;
};

struct Image {
    uint32_t width = 0;
    uint32_t height = 0;
    std::vector<uint8_t> rgb;
};

bool display_alive(const Client &client) {
    return client.display != nullptr && wl_display_get_error(client.display) == 0;
}

void disconnect_client(Client &client) {
    if (client.display == nullptr) {
        client = {};
        return;
    }
    if (!display_alive(client)) {
        client.mgr = nullptr;
        client.shm = nullptr;
        client.registry = nullptr;
        wl_display_disconnect(client.display);
        client = {};
        return;
    }
    if (client.mgr != nullptr) {
        hyprland_toplevel_export_manager_v1_destroy(client.mgr);
    }
    if (client.shm != nullptr) {
        wl_shm_destroy(client.shm);
    }
    if (client.registry != nullptr) {
        wl_registry_destroy(client.registry);
    }
    wl_display_disconnect(client.display);
    client = {};
}

void registry_global(
    void *data,
    wl_registry *registry,
    uint32_t name,
    const char *iface,
    uint32_t version
) {
    auto *client = static_cast<Client *>(data);
    if (std::strcmp(iface, wl_shm_interface.name) == 0) {
        client->shm = static_cast<wl_shm *>(
            wl_registry_bind(registry, name, &wl_shm_interface, 1)
        );
    } else if (std::strcmp(iface, hyprland_toplevel_export_manager_v1_interface.name) == 0) {
        const uint32_t max_ver = static_cast<uint32_t>(
            hyprland_toplevel_export_manager_v1_interface.version
        );
        const uint32_t bind = std::min(version, max_ver);
        client->mgr = static_cast<hyprland_toplevel_export_manager_v1 *>(
            wl_registry_bind(registry, name, &hyprland_toplevel_export_manager_v1_interface, bind)
        );
    }
}

void registry_remove(void *, wl_registry *, uint32_t) {}

const wl_registry_listener kRegistryListener = {registry_global, registry_remove};

bool connect_client(Client &client) {
    client.display = wl_display_connect(nullptr);
    if (client.display == nullptr) {
        return false;
    }
    client.registry = wl_display_get_registry(client.display);
    wl_registry_add_listener(client.registry, &kRegistryListener, &client);
    if (wl_display_roundtrip(client.display) < 0 || client.shm == nullptr || client.mgr == nullptr) {
        disconnect_client(client);
        return false;
    }
    return true;
}

uint32_t parse_handle_low(const char *arg) {
    if (arg == nullptr) {
        return 0;
    }
    std::string hex(arg);
    while (!hex.empty() && (hex.front() == ' ' || hex.front() == '\t')) {
        hex.erase(hex.begin());
    }
    if (hex.size() > 2 && hex[0] == '0' && (hex[1] == 'x' || hex[1] == 'X')) {
        hex = hex.substr(2);
    }
    if (hex.empty() || hex.size() > 20) {
        return 0;
    }
    for (char c : hex) {
        const bool is_hex = (c >= '0' && c <= '9')
            || (c >= 'a' && c <= 'f')
            || (c >= 'A' && c <= 'F');
        if (!is_hex) {
            return 0;
        }
    }
    try {
        const unsigned long long value = std::stoull(hex, nullptr, 16);
        return static_cast<uint32_t>(value & 0xFFFFFFFFull);
    } catch (...) {
        return 0;
    }
}

bool is_supported_format(uint32_t format) {
    return format == WL_SHM_FORMAT_XRGB8888
        || format == WL_SHM_FORMAT_ARGB8888
        || format == WL_SHM_FORMAT_XBGR8888
        || format == WL_SHM_FORMAT_ABGR8888;
}

void on_buffer(
    void *data,
    hyprland_toplevel_export_frame_v1 *,
    uint32_t format,
    uint32_t width,
    uint32_t height,
    uint32_t stride
) {
    auto *snap = static_cast<Snap *>(data);
    if (!is_supported_format(format)) {
        return;
    }
    // Prefer XRGB8888/ARGB8888 if the compositor advertises multiple formats.
    const bool preferred = (format == WL_SHM_FORMAT_XRGB8888 || format == WL_SHM_FORMAT_ARGB8888);
    if (!snap->has_buffer || preferred) {
        snap->has_buffer = true;
        snap->format = format;
        snap->width = width;
        snap->height = height;
        snap->stride = stride;
    }
}

void on_damage(void *, hyprland_toplevel_export_frame_v1 *, uint32_t, uint32_t, uint32_t, uint32_t) {}

void on_flags(void *data, hyprland_toplevel_export_frame_v1 *, uint32_t flags) {
    auto *snap = static_cast<Snap *>(data);
    if ((flags & HYPRLAND_TOPLEVEL_EXPORT_FRAME_V1_FLAGS_Y_INVERT) != 0) {
        snap->y_invert = true;
    }
}

void on_ready(void *data, hyprland_toplevel_export_frame_v1 *, uint32_t, uint32_t, uint32_t) {
    static_cast<Snap *>(data)->done = true;
}

void on_failed(void *data, hyprland_toplevel_export_frame_v1 *) {
    auto *snap = static_cast<Snap *>(data);
    snap->failed = true;
    snap->done = true;
}

void on_linux_dmabuf(void *, hyprland_toplevel_export_frame_v1 *, uint32_t, uint32_t, uint32_t) {}

bool alloc_shm(Snap *snap) {
    if (!snap->has_buffer || snap->width == 0 || snap->height == 0) {
        return false;
    }
    if (snap->width > 16384 || snap->height > 16384) {
        return false;
    }
    const uint64_t min_stride = static_cast<uint64_t>(snap->width) * 4u;
    if (static_cast<uint64_t>(snap->stride) < min_stride) {
        return false;
    }
    if (!is_supported_format(snap->format)) {
        return false;
    }
    const uint64_t bytes64 = static_cast<uint64_t>(snap->stride) * static_cast<uint64_t>(snap->height);
    if (bytes64 == 0 || bytes64 > (256ull * 1024ull * 1024ull)) {
        return false;
    }
    const size_t bytes = static_cast<size_t>(bytes64);
    const int fd = memfd_create("lockin-grab", MFD_CLOEXEC);
    if (fd < 0) {
        return false;
    }
    if (ftruncate(fd, static_cast<off_t>(bytes)) < 0) {
        close(fd);
        return false;
    }
    void *mem = mmap(nullptr, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (mem == MAP_FAILED) {
        close(fd);
        return false;
    }
    wl_shm_pool *pool = wl_shm_create_pool(snap->client->shm, fd, static_cast<int32_t>(bytes));
    if (pool == nullptr) {
        munmap(mem, bytes);
        close(fd);
        return false;
    }
    wl_buffer *buffer = wl_shm_pool_create_buffer(
        pool,
        0,
        static_cast<int32_t>(snap->width),
        static_cast<int32_t>(snap->height),
        static_cast<int32_t>(snap->stride),
        snap->format
    );
    if (buffer == nullptr) {
        wl_shm_pool_destroy(pool);
        munmap(mem, bytes);
        close(fd);
        return false;
    }
    snap->shm.fd = fd;
    snap->shm.mem = mem;
    snap->shm.size = bytes;
    snap->shm.pool = pool;
    snap->shm.buffer = buffer;
    return true;
}

void on_buffer_done(void *data, hyprland_toplevel_export_frame_v1 *frame) {
    auto *snap = static_cast<Snap *>(data);
    if (!alloc_shm(snap)) {
        snap->failed = true;
        snap->done = true;
        return;
    }
    hyprland_toplevel_export_frame_v1_copy(frame, snap->shm.buffer, 1);
}

const hyprland_toplevel_export_frame_v1_listener kFrameListener = {
    on_buffer,
    on_damage,
    on_flags,
    on_ready,
    on_failed,
    on_linux_dmabuf,
    on_buffer_done,
};

bool dispatch_until(wl_display *display, const Snap &snap, int timeout_ms) {
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(timeout_ms);
    while (!snap.done) {
        while (wl_display_prepare_read(display) != 0) {
            if (wl_display_dispatch_pending(display) < 0) {
                return false;
            }
            if (snap.done) {
                return true;
            }
        }
        if (wl_display_flush(display) < 0 && errno != EAGAIN) {
            wl_display_cancel_read(display);
            return false;
        }
        const auto now = std::chrono::steady_clock::now();
        if (now >= deadline) {
            wl_display_cancel_read(display);
            return false;
        }
        const auto remain = std::chrono::duration_cast<std::chrono::milliseconds>(deadline - now).count();
        pollfd pfd {};
        pfd.fd = wl_display_get_fd(display);
        pfd.events = POLLIN;
        const int polled = poll(&pfd, 1, static_cast<int>(remain));
        if (polled <= 0) {
            wl_display_cancel_read(display);
            if (polled < 0 && errno == EINTR) {
                continue;
            }
            return false;
        }
        if (wl_display_read_events(display) < 0) {
            return false;
        }
        if (wl_display_dispatch_pending(display) < 0) {
            return false;
        }
    }
    return true;
}

bool pixels_from_shm(const Snap &snap, uint32_t max_edge, Image &out) {
    if (snap.shm.mem == nullptr || snap.width == 0 || snap.height == 0) {
        return false;
    }
    uint32_t dst_w = snap.width;
    uint32_t dst_h = snap.height;
    if (max_edge > 0 && std::max(snap.width, snap.height) > max_edge) {
        if (snap.width >= snap.height) {
            dst_w = max_edge;
            dst_h = std::max<uint32_t>(
                1,
                static_cast<uint32_t>((static_cast<uint64_t>(snap.height) * max_edge) / snap.width)
            );
        } else {
            dst_h = max_edge;
            dst_w = std::max<uint32_t>(
                1,
                static_cast<uint32_t>((static_cast<uint64_t>(snap.width) * max_edge) / snap.height)
            );
        }
    }
    out.width = dst_w;
    out.height = dst_h;
    out.rgb.assign(static_cast<size_t>(dst_w) * dst_h * 3, 0);

    if (static_cast<uint64_t>(snap.stride) * static_cast<uint64_t>(snap.height) > snap.shm.size) {
        return false;
    }
    const auto *src = static_cast<const uint8_t *>(snap.shm.mem);
    const bool is_bgrx = (snap.format == WL_SHM_FORMAT_XRGB8888 || snap.format == WL_SHM_FORMAT_ARGB8888);

    for (uint32_t y = 0; y < dst_h; y++) {
        uint32_t sy = (dst_h == snap.height)
            ? y
            : static_cast<uint32_t>((static_cast<uint64_t>(y) * snap.height) / dst_h);
        if (sy >= snap.height) {
            sy = snap.height - 1;
        }
        const uint32_t src_y = snap.y_invert ? (snap.height - 1 - sy) : sy;
        const uint8_t *row = src + static_cast<size_t>(src_y) * snap.stride;
        uint8_t *dst = out.rgb.data() + static_cast<size_t>(y) * dst_w * 3;
        for (uint32_t x = 0; x < dst_w; x++) {
            uint32_t sx = (dst_w == snap.width)
                ? x
                : static_cast<uint32_t>((static_cast<uint64_t>(x) * snap.width) / dst_w);
            if (sx >= snap.width) {
                sx = snap.width - 1;
            }
            const size_t o = static_cast<size_t>(sx) * 4;
            if (is_bgrx) {
                // Little-endian XRGB8888/ARGB8888 is [B, G, R, X/A] in memory.
                dst[x * 3] = row[o + 2];
                dst[x * 3 + 1] = row[o + 1];
                dst[x * 3 + 2] = row[o];
            } else {
                // Little-endian XBGR8888/ABGR8888 is [R, G, B, X/A] in memory.
                dst[x * 3] = row[o];
                dst[x * 3 + 1] = row[o + 1];
                dst[x * 3 + 2] = row[o + 2];
            }
        }
    }
    return true;
}

bool image_is_black(const Image &image) {
    if (image.rgb.empty() || image.width == 0 || image.height == 0) {
        return true;
    }
    const size_t pixels = static_cast<size_t>(image.width) * static_cast<size_t>(image.height);
    const size_t step = std::max<size_t>(1, pixels / 4000);
    double sum = 0.0;
    int n = 0;
    for (size_t i = 0; i < pixels; i += step) {
        const size_t o = i * 3;
        if (o + 2 >= image.rgb.size()) {
            break;
        }
        sum += (image.rgb[o] + image.rgb[o + 1] + image.rgb[o + 2]) / 3.0;
        n++;
    }
    return n == 0 || (sum / n) < 8.0;
}

void teardown_frame(Client &client, Snap &snap) {
    if (display_alive(client)) {
        if (snap.frame != nullptr) {
            hyprland_toplevel_export_frame_v1_destroy(snap.frame);
            snap.frame = nullptr;
        }
        snap.shm.reset();
        if (wl_display_roundtrip(client.display) < 0) {
            snap.frame = nullptr;
            snap.shm.buffer = nullptr;
            snap.shm.pool = nullptr;
        }
        return;
    }
    snap.frame = nullptr;
    snap.shm.buffer = nullptr;
    snap.shm.pool = nullptr;
}

// One frame on an already-connected display. Tears the screenshare down and roundtrips so a
// window closing can never race the compositor, but keeps the connection for the next frame.
int capture_one(Client &client, uint32_t handle, uint32_t max_edge, Image &image) {
    Snap snap;
    snap.client = &client;
    snap.frame = hyprland_toplevel_export_manager_v1_capture_toplevel(client.mgr, 0, handle);
    if (snap.frame == nullptr) {
        return 5;
    }
    hyprland_toplevel_export_frame_v1_add_listener(snap.frame, &kFrameListener, &snap);
    const bool finished = dispatch_until(client.display, snap, 2000);
    const bool copied =
        finished && snap.done && !snap.failed && pixels_from_shm(snap, max_edge, image);
    teardown_frame(client, snap);
    if (!finished || !copied) {
        return 5;
    }
    if (image_is_black(image)) {
        return 2;
    }
    return 0;
}

void write_u32(uint32_t value) {
    const uint8_t bytes[4] = {
        static_cast<uint8_t>(value & 0xFFu),
        static_cast<uint8_t>((value >> 8) & 0xFFu),
        static_cast<uint8_t>((value >> 16) & 0xFFu),
        static_cast<uint8_t>((value >> 24) & 0xFFu),
    };
    std::fwrite(bytes, 1, 4, stdout);
}

// length-prefixed record: u32 payload bytes, then status, width, height, and tightly packed RGB
// when the capture succeeded. A black or failed frame carries no pixels.
void write_record(uint32_t status, const Image &image) {
    const bool ok = status == 0;
    if (ok && image.rgb.size() > static_cast<size_t>(UINT32_MAX)) {
        write_u32(12);
        write_u32(5);
        write_u32(0);
        write_u32(0);
        std::fflush(stdout);
        return;
    }
    const uint32_t pixels = ok ? static_cast<uint32_t>(image.rgb.size()) : 0;
    write_u32(12 + pixels);
    write_u32(status);
    write_u32(ok ? image.width : 0);
    write_u32(ok ? image.height : 0);
    if (ok && pixels > 0) {
        std::fwrite(image.rgb.data(), 1, image.rgb.size(), stdout);
    }
    std::fflush(stdout);
}

// Reads `<hex-addr> <max-edge>` lines and writes one record each. One Wayland connection serves
// every frame. A dead compositor ends the process so the caller can start a fresh one.
int run_daemon() {
    Client client;
    if (!connect_client(client)) {
        return 4;
    }
    char line[256];
    while (std::fgets(line, static_cast<int>(sizeof(line)), stdin) != nullptr) {
        line[std::strcspn(line, "\r\n")] = '\0';
        if (line[0] == '\0' || std::strcmp(line, "quit") == 0) {
            break;
        }
        char hex[64] = {};
        unsigned long edge = 640;
        if (std::sscanf(line, "%63s %lu", hex, &edge) < 1) {
            write_record(5, Image {});
            continue;
        }
        if (edge > 8192) {
            edge = 8192;
        }
        const uint32_t handle = parse_handle_low(hex);
        Image image;
        const int status = handle == 0
            ? 5
            : capture_one(client, handle, static_cast<uint32_t>(edge), image);
        if (!display_alive(client)) {
            write_record(5, Image {});
            break;
        }
        write_record(static_cast<uint32_t>(status), image);
    }
    disconnect_client(client);
    return 0;
}

} // namespace

int main(int argc, char **argv) {
    if (argc >= 2 && std::strcmp(argv[1], "--daemon") == 0) {
        return run_daemon();
    }
    if (argc < 2) {
        std::fprintf(stderr, "usage: lockin-grab <hex-address> [--max-edge N] | --daemon\n");
        return 3;
    }
    const uint32_t handle = parse_handle_low(argv[1]);
    if (handle == 0) {
        std::fprintf(stderr, "lockin-grab: invalid address\n");
        return 3;
    }
    uint32_t max_edge = 640;
    for (int i = 2; i + 1 < argc; i++) {
        if (std::strcmp(argv[i], "--max-edge") == 0) {
            const long v = std::strtol(argv[i + 1], nullptr, 10);
            if (v >= 0 && v <= 8192) {
                max_edge = static_cast<uint32_t>(v);
            }
            i++;
        }
    }

    Client client;
    if (!connect_client(client)) {
        return 4;
    }
    Image image;
    const int status = capture_one(client, handle, max_edge, image);
    disconnect_client(client);
    if (status == 2) {
        return 2;
    }
    if (status != 0) {
        return 5;
    }

    std::fprintf(stdout, "P6\n%u %u\n255\n", image.width, image.height);
    if (!image.rgb.empty()) {
        const size_t wrote = std::fwrite(image.rgb.data(), 1, image.rgb.size(), stdout);
        if (wrote != image.rgb.size()) {
            return 5;
        }
    }
    std::fflush(stdout);
    return 0;
}
