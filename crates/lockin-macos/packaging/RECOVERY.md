# Lock-In v2 Mac Emergency Recovery

Hardening is scoped to Lock-In launchd jobs and Lock-In policy files. `brew`, Terminal, and unrelated `launchctl` jobs keep working while locked.

If you need to remove Lock-In enforcement from Recovery or a second admin account:

1. Boot Recovery, or sign in as another administrator.
2. Unload only the Lock-In jobs:
   ```bash
   sudo launchctl bootout system/dev.lockin.lockind
   sudo launchctl bootout system/dev.lockin.lockind-watchdog
   ```
3. Clear the immutable flag on Lock-In policy files only:
   ```bash
   sudo chflags -R nouchg "/Library/Application Support/Lock-In"
   ```
4. Remove the Lock-In pf anchor. Do not run `pfctl -F all`:
   ```bash
   sudo pfctl -a com.apple/lockin -F rules
   ```
5. Remove the launchd plists and binaries:
   ```bash
   sudo rm -f /Library/LaunchDaemons/dev.lockin.lockind.plist \
     /Library/LaunchDaemons/dev.lockin.lockind-watchdog.plist
   sudo rm -rf /Library/Lock-In
   ```
6. Reboot.

A root shell can still edit files. Do not close that hole by locking the rest of the Mac.
