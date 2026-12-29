import 'package:lockin_proto/lockin_proto.dart';
import 'package:test/test.dart';

void main() {
  test('a bundle survives the wire format the Rust core reads', () {
    final bundle = PolicyBundle(
      flows: [
        Flow(
          id: 'reddit',
          enabled: true,
          selects: [
            SelectorRef(
              extensionId: 'lockin.builtin.web',
              kind: 'host',
              key: 'reddit.com',
            ),
          ],
          explanation: Explanation(headline: 'Reddit is off during work.'),
          respond: ResponseLadder(
            steps: [ResponseStep(fromAttempt: 1, block: BlockAction())],
          ),
        ),
      ],
    );

    final decoded = PolicyBundle.fromBuffer(bundle.writeToBuffer());
    final flow = decoded.flows.single;

    expect(flow.selects.single.key, 'reddit.com');
    expect(flow.respond.steps.single.whichAction(), ResponseStep_Action.block);
  });
}
