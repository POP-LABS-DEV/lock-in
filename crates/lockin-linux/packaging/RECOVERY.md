# Lock-In v2 Linux Emergency Recovery

Because Lock-In v2 strictly scopes its hardening rules (Guardrail 2), normal root administration (`sudo pacman`, `sudo stash`, unrelated `systemctl`) remains functional while locked.

If you ever need to remove Lock-In enforcement from a live ISO or single-user recovery boot (`init=/bin/bash` or Arch live USB):

1. Mount your root partition (e.g. `mount /dev/nvme0n1p2 /mnt`).
2. Clear immutability flags and remove Lock-In drop-ins:
   ```bash
   chattr -i /mnt/etc/sudoers.d/99-lockin /mnt/etc/polkit-1/rules.d/49-lockin.rules \
     /mnt/etc/systemd/system/lockind.service.d/lockin-protect.conf \
     /mnt/etc/systemd/system/lockind-watchdog.service.d/lockin-protect.conf \
     /mnt/etc/cron.d/lockin-watchdog \
     /mnt/var/lib/lockin/protection-active 2>/dev/null || true

   rm -f /mnt/etc/sudoers.d/99-lockin \
     /mnt/etc/polkit-1/rules.d/49-lockin.rules \
     /mnt/etc/systemd/system/lockind.service.d/lockin-protect.conf \
     /mnt/etc/systemd/system/lockind-watchdog.service.d/lockin-protect.conf \
     /mnt/etc/cron.d/lockin-watchdog \
     /mnt/var/lib/lockin/protection-active
   ```
3. To thaw any frozen source directories:
   ```bash
   find /mnt/home/<user>/Engineering/lock-in -xdev -exec chattr -i {} +
   ```
4. To remove managed browser policies:
   ```bash
   for f in /mnt/etc/firefox/policies/policies.json \
            /mnt/etc/librewolf/policies/policies.json \
            /mnt/etc/chromium/policies/managed/lockin.json \
            /mnt/etc/opt/chrome/policies/managed/lockin.json \
            /mnt/etc/brave/policies/managed/lockin.json \
            /mnt/etc/vivaldi/policies/managed/lockin.json \
            /mnt/etc/opt/edge/policies/managed/lockin.json; do
     chattr -i "$f" 2>/dev/null || true
     rm -f "$f"
   done
   ```
5. Disable the service and reboot:
   ```bash
   arch-chroot /mnt systemctl disable lockind.service lockind-watchdog.timer
   ```
