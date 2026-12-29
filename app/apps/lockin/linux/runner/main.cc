#include "cli_status.h"
#include "my_application.h"

int main(int argc, char** argv) {
  int cli_exit = 0;
  if (lockin_cli_handle(argc, argv, &cli_exit)) {
    return cli_exit;
  }
  g_autoptr(MyApplication) app = my_application_new();
  return g_application_run(G_APPLICATION(app), argc, argv);
}
