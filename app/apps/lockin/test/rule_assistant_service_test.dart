import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin/relay/author_link.dart';
import 'package:lockin/relay/client.dart';
import 'package:lockin/relay/phone.dart';
import 'package:lockin/rules/rule_assistant_service.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('the provider accepts an ordinary callback', () async {
    final request = AssistFlowRequest();
    final container = ProviderContainer(
      overrides: [
        ruleAssistantServiceProvider.overrideWithValue((incoming) async {
          expect(incoming, same(request));
          expect(incoming.hasAuthorTicket(), isFalse);
          return AssistFlowResponse(reply: 'What should the new limit be?');
        }),
      ],
    );
    addTearDown(container.dispose);

    final reply = await container.read(ruleAssistantServiceProvider)(request);
    expect(reply.reply, 'What should the new limit be?');
  });

  test(
    'attach a fresh ticket and deadline without changing the draft',
    () async {
      final author = _AuthorStub();
      final address = await _serve(author);
      final links = <_AuthorLinkStub>[];
      final service = RuleAssistantService(
        authorOpen: () async {
          final link = _AuthorLinkStub(address, [links.length + 1]);
          links.add(link);
          return link;
        },
      );
      final request = AssistFlowRequest(
        draftContextJson: '{"title":"Daily limit"}',
        installed: ruleAssistantInstalled(PolicyBundle()),
        messages: [
          AssistFlowMessage(
            role: AssistFlowRole.ASSIST_FLOW_ROLE_USER,
            text: 'Change it to 30 minutes.',
          ),
        ],
      )..freeze();

      expect((await service.call(request)).reply, 'Use 30 minutes.');
      expect((await service.call(request)).reply, 'Use 30 minutes.');
      expect(request.hasAuthorTicket(), isFalse);
      expect(author.requests.map((received) => received.authorTicket), [
        [1],
        [2],
      ]);
      for (final received in author.requests) {
        expect(received.draftContextJson, request.draftContextJson);
        expect(received.messages, request.messages);
        expect(received.installed.map((item) => '${item.id}@${item.version}'), [
          'lockin.builtin.apps@1',
          'lockin.builtin.web@1',
        ]);
      }
      expect(author.deadlines, hasLength(2));
      for (final timeout in author.deadlines) {
        expect(timeout, inInclusiveRange(1, 30000));
      }
      expect(links.every((link) => link.closed), isTrue);
    },
  );

  test('reuse the live device session without closing the relay', () async {
    final author = _AuthorStub();
    final address = await _serve(author);
    final relay = _RelayStub(address);
    final service = RuleAssistantService(
      phone: _PhoneStub(relay),
      authorOpen: () => throw StateError('Should use the live relay session'),
    );

    await service.call(AssistFlowRequest(authorTicket: [9]));

    expect(relay.usedToken, 'test-session');
    expect(author.requests.single.authorTicket, [4]);
    expect(relay.closed, isFalse);
  });

  test(
    'gRPC failures are actionable and do not expose server details',
    () async {
      final author = _AuthorStub();
      final address = await _serve(author);
      for (final (code, message) in [
        (StatusCode.unimplemented, 'does not support'),
        (StatusCode.unavailable, 'Check your connection'),
        (StatusCode.deadlineExceeded, 'took too long'),
        (StatusCode.permissionDenied, 'not allowed'),
        (StatusCode.unauthenticated, 'could not verify'),
        (StatusCode.resourceExhausted, 'limit has been reached'),
        (StatusCode.internal, 'could not respond'),
      ]) {
        author.error = GrpcError.custom(code, 'private server detail');
        final link = _AuthorLinkStub(address, [1]);
        final service = RuleAssistantService(authorOpen: () async => link);

        await expectLater(
          service.call(AssistFlowRequest()),
          throwsA(
            isA<FormatException>().having(
              (error) => error.message,
              'message',
              allOf(
                contains(message),
                isNot(contains('private server detail')),
              ),
            ),
          ),
        );
        expect(link.closed, isTrue);
      }
    },
  );

  test('missing relay device does not try an author call', () async {
    final service = RuleAssistantService(authorOpen: () async => null);
    await expectLater(
      service.call(AssistFlowRequest()),
      throwsA(
        isA<FormatException>().having(
          (error) => error.message,
          'message',
          contains('needs a relay device'),
        ),
      ),
    );
  });

  test('an empty ticket fails before dialing and closes the link', () async {
    final link = _AuthorLinkStub('invalid address', []);
    final service = RuleAssistantService(authorOpen: () async => link);
    await expectLater(
      service.call(AssistFlowRequest(authorTicket: [9])),
      throwsA(
        isA<FormatException>().having(
          (error) => error.message,
          'message',
          contains('ticket was empty'),
        ),
      ),
    );
    expect(link.closed, isTrue);
  });

  test('an invalid author address is not included in the error', () async {
    final link = _AuthorLinkStub('ftp://private.example', [1]);
    final service = RuleAssistantService(authorOpen: () async => link);
    await expectLater(
      service.call(AssistFlowRequest()),
      throwsA(
        isA<FormatException>().having(
          (error) => error.message,
          'message',
          'The rule assistant address is invalid.',
        ),
      ),
    );
    expect(link.closed, isTrue);
  });
}

Future<String> _serve(_AuthorStub author) async {
  final server = Server.create(services: [author]);
  await server.serve(address: '127.0.0.1', port: 0);
  addTearDown(server.shutdown);
  return '127.0.0.1:${server.port}';
}

class _AuthorLinkStub implements AuthorLink {
  _AuthorLinkStub(this.authorAddress, this.issued);

  @override
  final String authorAddress;
  final List<int> issued;
  bool closed = false;

  @override
  Future<List<int>> ticket() async => issued;

  @override
  Future<void> close() async => closed = true;

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

class _PhoneStub implements Phone {
  _PhoneStub(this.client);

  @override
  final RelayClient client;
  @override
  final session = DeviceSession(
    keyId: '',
    ed25519: [],
    x25519: [],
    deviceId: '',
    accountId: '',
    token: 'test-session',
  );

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

class _RelayStub implements RelayClient {
  _RelayStub(this.address);

  final String address;
  String? usedToken;
  bool closed = false;

  @override
  String authorAddress() => address;

  @override
  Future<List<int>> issueTicket(String token) async {
    usedToken = token;
    return [4];
  }

  @override
  Future<void> close() async => closed = true;

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

class _AuthorStub extends AuthorServiceBase {
  final requests = <AssistFlowRequest>[];
  final deadlines = <int?>[];
  GrpcError? error;

  @override
  Future<AssistFlowResponse> assistFlow(
    ServiceCall call,
    AssistFlowRequest request,
  ) async {
    requests.add(request);
    deadlines.add(call.deadline?.difference(DateTime.now()).inMilliseconds);
    final failure = error;
    if (failure != null) throw failure;
    return AssistFlowResponse(reply: 'Use 30 minutes.');
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}
