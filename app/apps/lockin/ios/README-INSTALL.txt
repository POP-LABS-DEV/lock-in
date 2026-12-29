Lock-In iPhone install

This tree can enforce on a real iPhone. The simulator build is for compile
and UI only. Screen Time, the packet tunnel, and Safari filtering need a
signed device with the entitlements below.

Simulator
1. just ios build
2. xcrun simctl install booted dist/ios/Runner.app
3. xcrun simctl launch booted chrisalexanderpop.lockin.app
Simulator cannot grant Family Controls, Network Extension, or Safari
extension runtime the way a phone does.

Xcode device install
1. Open app/apps/lockin/ios/Runner.xcworkspace
2. Select the Runner target and each appex: PacketTunnel, SafariExtension,
   ContentBlocker, DeviceActivityMonitor, ShieldAction, ShieldConfiguration
3. Set a development team. Enable the App Group
   group.chrisalexanderpop.lockin.app on every target.
4. Enable Family Controls on Runner, DeviceActivityMonitor, ShieldAction,
   and ShieldConfiguration.
5. Enable Network Extensions (packet-tunnel-provider) on Runner and
   PacketTunnel.
6. Run on a physical iPhone. Accept Screen Time, VPN, notifications,
   location, and calendar prompts. Turn on the Lock-In Safari extension
   and content blocker in Settings → Safari → Extensions.

Apple Configurator supervised profile
A personal supervised phone does not need Apple Business Manager.
1. Supervise the iPhone in Apple Configurator.
2. Install dist or app/apps/lockin/ios/mdm/LockIn-Supervised.mobileconfig
3. The always-on packet-tunnel payload names
   chrisalexanderpop.lockin.app.PacketTunnel
4. Recovery notes are in app/apps/lockin/ios/mdm/RECOVERY.txt
Stock unsupervised phones ignore always-on VPN, prevent-app-removal,
account restrictions, and Safari private-browsing limits.

Required entitlements
- Family Controls
- Network Extension packet-tunnel-provider
- App Group group.chrisalexanderpop.lockin.app
- Access Wi-Fi Information (SSID for place/network rules)

What iPhone cannot do
- Overlay other apps, read other apps' accessibility trees, or take silent
  screenshots of Instagram or YouTube
- NFC keyfob unlock (Core NFC cannot run the Android flow)
- Tor (Arti does not compile for iOS)
- Per-app packet attribution (the tunnel cannot see other apps' uids)

User test on a real iPhone: shield a picked app, start the VPN and load a
blocked host, turn on the Safari extension, and confirm the content blocker
reloads after a policy change.
