#include "cli_status.h"

#include <glib.h>
#include <poll.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#include <cerrno>
#include <cstring>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>

namespace {

const char* const kProtectionFlagPath = "/var/lib/lockin/protection-active";
const char* const kDaemonSocketPath = "/run/lockin/lockind.sock";
const char* const kTunnelDirPath = "/sys/class/net/lockin0";
const char* const kTunnelOperstatePath = "/sys/class/net/lockin0/operstate";

const char* const kUsageText =
    "Usage: lockin [COMMAND]\n"
    "\n"
    "Commands:\n"
    "  status      Print protection, daemon, and tunnel status\n"
    "  help        Show this help message\n"
    "\n"
    "Options:\n"
    "  -h, --help  Show this help message\n"
    "\n"
    "Run with no arguments to open the Lock-In window.\n";

std::string trim(const std::string& input) {
  const std::string::size_type start = input.find_first_not_of(" \t\r\n");
  if (start == std::string::npos) return "";
  const std::string::size_type end = input.find_last_not_of(" \t\r\n");
  return input.substr(start, end - start + 1);
}

bool starts_with(const char* value, const char* prefix) {
  return std::strncmp(value, prefix, std::strlen(prefix)) == 0;
}

enum class ProtectionState { kActive, kInactive, kUnreadable };

ProtectionState read_protection_state(const char* path) {
  struct stat st;
  if (stat(path, &st) != 0) {
    return errno == ENOENT ? ProtectionState::kInactive
                           : ProtectionState::kUnreadable;
  }
  std::ifstream in(path);
  if (!in.is_open()) {
    return ProtectionState::kUnreadable;
  }
  std::ostringstream buffer;
  buffer << in.rdbuf();
  if (in.bad()) {
    return ProtectionState::kUnreadable;
  }
  return trim(buffer.str()) == "0" ? ProtectionState::kInactive
                                   : ProtectionState::kActive;
}

bool probe_daemon_socket(const char* path) {
  const size_t path_len = std::strlen(path);
  struct sockaddr_un addr;
  if (path_len == 0 || path_len >= sizeof(addr.sun_path)) {
    return false;
  }

  const int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
  if (fd < 0) {
    return false;
  }

  std::memset(&addr, 0, sizeof(addr));
  addr.sun_family = AF_UNIX;
  std::memcpy(addr.sun_path, path, path_len);

  bool reachable = false;
  const int rc =
      connect(fd, reinterpret_cast<struct sockaddr*>(&addr), sizeof(addr));
  if (rc == 0) {
    reachable = true;
  } else if (errno == EINPROGRESS) {
    struct pollfd pfd;
    pfd.fd = fd;
    pfd.events = POLLOUT;
    pfd.revents = 0;
    if (poll(&pfd, 1, 500) > 0) {
      int so_err = 0;
      socklen_t len = sizeof(so_err);
      if (getsockopt(fd, SOL_SOCKET, SO_ERROR, &so_err, &len) == 0 &&
          so_err == 0) {
        reachable = true;
      }
    }
  }

  close(fd);
  return reachable;
}

std::string probe_service_state() {
  gchar* argv[] = {const_cast<gchar*>("systemctl"),
                   const_cast<gchar*>("is-active"),
                   const_cast<gchar*>("lockind.service"), nullptr};
  gchar* out = nullptr;
  gint wait_status = 0;
  const gboolean ok = g_spawn_sync(
      nullptr, argv, nullptr,
      static_cast<GSpawnFlags>(G_SPAWN_SEARCH_PATH | G_SPAWN_STDERR_TO_DEV_NULL),
      nullptr, nullptr, &out, nullptr, &wait_status, nullptr);
  std::string result;
  if (ok && out != nullptr) {
    result = trim(out);
  }
  g_free(out);
  return result;
}

bool dir_exists(const char* path) {
  struct stat st;
  return stat(path, &st) == 0 && S_ISDIR(st.st_mode);
}

std::string read_trimmed_file_or_empty(const char* path) {
  std::ifstream in(path);
  if (!in.is_open()) return "";
  std::ostringstream buffer;
  buffer << in.rdbuf();
  return trim(buffer.str());
}

void print_status() {
  const ProtectionState protection = read_protection_state(kProtectionFlagPath);
  const bool socket_reachable = probe_daemon_socket(kDaemonSocketPath);
  const std::string service = probe_service_state();
  const bool tunnel_present = dir_exists(kTunnelDirPath);
  const std::string oper =
      tunnel_present ? read_trimmed_file_or_empty(kTunnelOperstatePath) : "";

  const char* protection_text = "off";
  if (protection == ProtectionState::kActive) {
    protection_text = "on";
  } else if (protection == ProtectionState::kUnreadable) {
    protection_text = "unknown (unreadable)";
  }

  const char* socket_label =
      socket_reachable ? "socket reachable" : "socket unreachable";
  std::string daemon_text;
  if (!service.empty() && service != "unknown") {
    daemon_text = service + " (" + socket_label + ")";
  } else if (socket_reachable) {
    daemon_text = "running (socket reachable)";
  } else {
    daemon_text = "not reachable";
  }

  const bool daemon_likely_running = socket_reachable || service == "active";
  std::string tunnel_text;
  if (tunnel_present) {
    if (oper == "up") {
      tunnel_text = "lockin0 up";
    } else if (oper == "down") {
      tunnel_text = "lockin0 down";
    } else if (!oper.empty()) {
      tunnel_text = "lockin0 present (operstate: " + oper + ")";
    } else {
      tunnel_text = "lockin0 present";
    }
  } else if (daemon_likely_running) {
    tunnel_text =
        "lockin0 absent (NFQUEUE direct or DNS-only mode requires root to "
        "inspect)";
  } else {
    tunnel_text = "down (lockin0 absent)";
  }

  std::cout << "Protection: " << protection_text << "\n"
            << "Daemon:     " << daemon_text << "\n"
            << "Tunnel:     " << tunnel_text << "\n";
}

}  // namespace

bool lockin_cli_handle(int argc, char** argv, int* exit_code) {
  if (argc <= 1) {
    return false;
  }

  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--help") == 0 ||
        std::strcmp(argv[i], "-h") == 0) {
      std::cout << kUsageText;
      if (exit_code != nullptr) *exit_code = 0;
      return true;
    }
  }

  if (std::strcmp(argv[1], "help") == 0) {
    if (argc == 2) {
      std::cout << kUsageText;
      if (exit_code != nullptr) *exit_code = 0;
      return true;
    }
    std::cerr << "Unknown argument: " << argv[2]
              << "\nRun 'lockin --help' for usage.\n";
    if (exit_code != nullptr) *exit_code = 2;
    return true;
  }

  if (std::strcmp(argv[1], "status") == 0) {
    if (argc == 2) {
      print_status();
      if (exit_code != nullptr) *exit_code = 0;
      return true;
    }
    std::cerr << "Unknown argument: " << argv[2]
              << "\nRun 'lockin --help' for usage.\n";
    if (exit_code != nullptr) *exit_code = 2;
    return true;
  }

  for (int i = 1; i < argc; ++i) {
    if (!starts_with(argv[i], "--route=")) {
      std::cerr << "Unknown argument: " << argv[i]
                << "\nRun 'lockin --help' for usage.\n";
      if (exit_code != nullptr) *exit_code = 2;
      return true;
    }
  }

  return false;
}
