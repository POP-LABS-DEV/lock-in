import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../device/facts.dart';
import '../device/protect_page.dart';
import '../device/protection_facts.dart';
import '../platform/capabilities.dart';
import 'onboarding.dart';

const welcomePoints = [
  FirstOpenPoint(
    icon: Icons.rule_rounded,
    title: 'Rules for apps and sites',
    subtitle: 'Blocks, timers, and daily limits run on this device.',
  ),
  FirstOpenPoint(
    icon: Icons.lock_outline_rounded,
    title: 'Protection you set once',
    subtitle: 'Turning it off takes a passphrase, a buddy, or a wait.',
  ),
  FirstOpenPoint(
    icon: Icons.phone_android_rounded,
    title: 'Stays on the phone',
    subtitle: 'Nothing about your use leaves the device.',
  ),
];

const welcomeSteps = [
  FirstOpenStep(
    title: 'Permissions',
    body: 'Accessibility, usage access, draw over other apps, notifications.',
  ),
  FirstOpenStep(
    title: 'Default browser',
    body: 'Links go through Lock-In so site rules apply.',
  ),
  FirstOpenStep(
    title: 'Device admin',
    body: 'Locks uninstall and system settings from a computer.',
  ),
  FirstOpenStep(title: 'Protection', body: 'Pick what turning it off takes.'),
];

const macWelcomeSteps = [
  FirstOpenStep(
    title: 'Permissions',
    body: 'Accessibility, Screen Recording, and the Lock-In daemon.',
  ),
  FirstOpenStep(
    title: 'Browsers',
    body: 'Chrome, Firefox, Edge, Brave, and Safari apply site rules.',
  ),
  FirstOpenStep(
    title: 'Network',
    body: 'The Mac tunnel filters traffic after the daemon is allowed.',
  ),
  FirstOpenStep(title: 'Protection', body: 'Pick what turning it off takes.'),
];

const iosWelcomeSteps = [
  FirstOpenStep(
    title: 'Permissions',
    body: 'Screen Time, the Lock-In VPN, Safari, and notifications.',
  ),
  FirstOpenStep(
    title: 'Safari extension',
    body: 'Safari applies site rules Lock-In already decided.',
  ),
  FirstOpenStep(
    title: 'App shields',
    body: 'Pick the apps Family Controls can shield.',
  ),
  FirstOpenStep(title: 'Protection', body: 'Pick what turning it off takes.'),
];

class WelcomePage extends ConsumerWidget {
  const WelcomePage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final onboarding = ref.watch(onboardingProvider);
    final started = onboarding.step > 0;
    return FirstOpenScreen(
      points: welcomePoints,
      steps: PlatformCapabilities.isIOS
          ? iosWelcomeSteps
          : PlatformCapabilities.isMacOS
          ? macWelcomeSteps
          : welcomeSteps,
      done: onboarding.step,
      kicker: started ? 'Setup started' : 'Not set up yet',
      startLabel: started ? 'Continue setup' : 'Start setup',
      onStart: () => context.go('/welcome/step'),
      onOpenPrivacy: () => context.push('/settings/legal'),
    );
  }
}

class OnboardingStepPage extends ConsumerStatefulWidget {
  const OnboardingStepPage({super.key});

  @override
  ConsumerState<OnboardingStepPage> createState() => _OnboardingStepPageState();
}

class _OnboardingStepPageState extends ConsumerState<OnboardingStepPage> {
  late final AppLifecycleListener _lifecycle;
  DeviceState? _device;
  Commitment? _commitment;
  String? _fault;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(onResume: () => unawaited(_load()));
    unawaited(_load());
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    try {
      final bytes = await ref.read(deviceRepoProvider).state();
      final commitmentBytes = await ref.read(commitmentRepoProvider).read();
      if (!mounted) return;
      setState(() {
        _device = decodeDevice(bytes);
        _commitment = decodeCommitment(commitmentBytes);
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not read this device.');
    }
  }

  Future<void> _fix(String step) async {
    final repo = ref.read(deviceRepoProvider);
    final result = step == 'browser'
        ? await repo.requestBrowserRole()
        : await repo.openPermission(step);
    if (!mounted) return;
    if (!result.ok) {
      setState(() => _fault = result.reason ?? 'Could not open that setting.');
    }
    await _load();
  }

  Future<void> _move(int step) async {
    await ref.read(onboardingProvider).moveTo(step);
  }

  Future<void> _finish() async {
    await ref.read(onboardingProvider).finish();
    if (mounted) context.go('/');
  }

  void _back(int step) {
    if (step == 0) {
      context.go('/welcome');
    } else {
      unawaited(_move(step - 1));
    }
  }

  @override
  Widget build(BuildContext context) {
    final step = ref.watch(onboardingProvider).step;
    if (step >= onboardingSteps) {
      return const LockinScaffold(title: 'Setup', body: SizedBox.shrink());
    }
    if (step == onboardingSteps - 1) {
      return ProtectPage(
        title: 'Setup',
        onBack: () => _back(step),
        onDone: () => unawaited(_finish()),
        onSkip: () => unawaited(_finish()),
      );
    }
    final device = _device;
    if (device == null) {
      return LockinScaffold(
        title: 'Setup',
        onBack: () => _back(step),
        body: Center(child: Text(_fault ?? 'Reading this device.')),
      );
    }
    void next() => unawaited(_move(step + 1));
    final bits = device.permissions;
    if (PlatformCapabilities.isIOS) {
      return switch (step) {
        0 => _permissions(step, bits, next),
        1 => _iosSafari(step, bits, next),
        _ => _permissions(step, bits, next),
      };
    }
    return switch (step) {
      0 => _permissions(step, bits, next),
      1 => _browser(step, device, next),
      _ => _admin(step, bits, next),
    };
  }

  Widget _permissions(int step, PermissionBits bits, VoidCallback next) {
    final needed = permissionLines(bits);
    final missing = needed.where((line) => !line.granted).toList();
    final first = missing.isEmpty ? null : missing.first;
    return SetupStepScreen(
      index: step,
      count: onboardingSteps,
      onBack: () => _back(step),
      headline: PlatformCapabilities.isIOS
          ? 'Let Lock-In shield apps and sites'
          : 'Let Lock-In see what is open',
      body: first == null
          ? 'Everything needed is on.'
          : PlatformCapabilities.isIOS
          ? 'Screen Time, the VPN, and Safari have to be on before rules can hold.'
          : 'Blocks miss apps until these are on. Each one opens Android settings.',
      needed: needed,
      optional: PlatformCapabilities.isIOS
          ? const []
          : [optionalPermissionLines(bits).first],
      notice: _fault ?? 'These stay on this device.',
      primaryLabel: first == null
          ? 'Continue'
          : 'Turn on ${first.title.toLowerCase()}',
      primaryIcon: first == null
          ? Icons.arrow_forward_rounded
          : Icons.open_in_new_rounded,
      onPrimary: first == null ? next : () => unawaited(_fix(first.step)),
      secondaryLabel: first == null ? null : 'Do this later',
      onSecondary: next,
      onFix: (id) => unawaited(_fix(id)),
    );
  }

  Widget _iosSafari(int step, PermissionBits bits, VoidCallback next) {
    return SetupStepScreen(
      index: step,
      count: onboardingSteps,
      onBack: () => _back(step),
      headline: 'Turn on the Safari extension',
      body: 'Safari is the browser Lock-In can filter. Chrome and Firefox on iOS cannot load this extension.',
      needed: [
        PermissionLine(
          step: 'safari',
          icon: Icons.language_rounded,
          title: 'Safari extension',
          why: 'Enable Lock-In in Safari settings after the app is installed.',
          granted: bits.overlay,
        ),
      ],
      notice: _fault,
      primaryLabel: 'Open Safari settings',
      primaryIcon: Icons.open_in_new_rounded,
      onPrimary: () => unawaited(_fix('safari')),
      secondaryLabel: 'Continue',
      onSecondary: () => unawaited(_move(onboardingSteps - 1)),
      onFix: (id) => unawaited(_fix(id)),
    );
  }

  Widget _browser(int step, DeviceState device, VoidCallback next) {
    final held = device.browserRoleHeld;
    return SetupStepScreen(
      index: step,
      count: onboardingSteps,
      onBack: () => _back(step),
      headline: 'Open links through Lock-In',
      body: 'Lock-In checks the site, then hands the link to the browser you pick.',
      needed: [browserLine(held: held)],
      notice: _fault,
      primaryLabel: held ? 'Continue' : 'Make Lock-In the default browser',
      primaryIcon: held
          ? Icons.arrow_forward_rounded
          : Icons.open_in_new_rounded,
      onPrimary: held ? next : () => unawaited(_fix('browser')),
      secondaryLabel: held ? null : 'Skip',
      onSecondary: next,
      onFix: (id) => unawaited(_fix(id)),
    );
  }

  Widget _admin(int step, PermissionBits bits, VoidCallback next) {
    final admin = deviceAdminLine(bits);
    final owner = _device?.provisioning.deviceOwner ?? false;
    final commitment = _commitment;
    return SetupStepScreen(
      index: step,
      count: onboardingSteps,
      optionalStep: true,
      onBack: () => _back(step),
      headline: 'Device admin and owner',
      body: owner
          ? 'Lock-In is device owner. Protection can block uninstall and settings changes.'
          : 'Device owner is optional. Delete Private Space, remove every account, then set it from a computer. Reboot if it still says accounts are on the phone.',
      optional: [admin],
      extra: owner || commitment == null
          ? null
          : Align(
              alignment: Alignment.centerLeft,
              child: TextButton(
                onPressed: () => unawaited(
                  openDeviceOwnerHelp(
                    context,
                    shieldLines(
                      deviceLockLevel(commitment).protections,
                      owner: owner,
                      accessibility: bits.accessibility,
                    ),
                  ),
                ),
                child: const Text('What device owner adds'),
              ),
            ),
      notice: _fault,
      primaryLabel: admin.granted || owner
          ? 'Continue'
          : 'Turn on device admin',
      primaryIcon: admin.granted || owner
          ? Icons.arrow_forward_rounded
          : Icons.open_in_new_rounded,
      onPrimary: admin.granted || owner
          ? next
          : () => unawaited(_fix('device_admin')),
      secondaryLabel: admin.granted || owner ? null : 'Skip for now',
      onSecondary: next,
      onFix: (id) => unawaited(_fix(id)),
    );
  }
}
