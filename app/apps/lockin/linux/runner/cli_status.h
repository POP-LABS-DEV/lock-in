#ifndef FLUTTER_CLI_STATUS_H_
#define FLUTTER_CLI_STATUS_H_

// Handles non-GUI CLI invocations (`status`, `--help`, `-h`, `help`, and
// unknown arguments) before GTK initializes or connects to a running window.
//
// Returns true when the caller should exit immediately with *exit_code.
bool lockin_cli_handle(int argc, char** argv, int* exit_code);

#endif  // FLUTTER_CLI_STATUS_H_
