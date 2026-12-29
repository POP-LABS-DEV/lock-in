import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/device/facts.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('shizuku setup installs until the app is on the phone', () {
    final absent = ProvisioningStep(
      id: 'shizuku',
      title: 'Shizuku',
      detail: 'Optional. Lock-In downloads Shizuku and installs it so Namida and Download Protection can reach app folders.',
      state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
    );
    expect(setupViews([absent]).single.actionLabel, 'Install Shizuku');
    expect(shizukuSetupBusy(absent.detail), isFalse);

    final downloading = ProvisioningStep(
      id: 'shizuku',
      title: 'Shizuku',
      detail: 'Downloading Shizuku.',
      state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
    );
    expect(setupViews([downloading]).single.actionLabel, 'Install Shizuku');
    expect(shizukuSetupBusy(downloading.detail), isTrue);
    expect(shizukuSetupBusy('Installing Shizuku.'), isTrue);
    expect(shizukuSetupBusy('Confirm the Shizuku install.'), isFalse);

    final installed = ProvisioningStep(
      id: 'shizuku',
      title: 'Shizuku',
      detail: 'Shizuku is installed. Open it and start the service. Device Owner grants access automatically.',
      state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
    );
    expect(setupViews([installed]).single.actionLabel, 'Open Shizuku');
  });
}
