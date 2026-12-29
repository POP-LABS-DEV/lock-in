import 'dart:async';
import 'dart:io';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin_proto/lockin_proto.dart';
// The public barrel hides the author type because there is a policy type
// with the same name.
// ignore: implementation_imports
import 'package:lockin_proto/src/gen/lockin/author/v1/author.pb.dart'
    as author
    show InstalledExtension;

import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import '../relay/author_call.dart';
import '../relay/author_link.dart';
import '../relay/client.dart';
import '../relay/phone.dart';

typedef RuleAssistantCall = Future<AssistFlowResponse> Function(
  AssistFlowRequest request,
);

final ruleAssistantServiceProvider = Provider<RuleAssistantCall>((ref) {
  final session = ref.watch(buddySessionProvider);
  return RuleAssistantService(
    phone: session is BuddySession ? session.phone : null,
  ).call;
});

/// The author only needs extension IDs and versions, not the bundle.
List<author.InstalledExtension> ruleAssistantInstalled(PolicyBundle bundle) {
  return [
    for (final item in authorInstalled(bundle))
      author.InstalledExtension(id: item.id, version: item.version),
  ];
}

/// Stateless transport for the editor's draft-only assistant.
class RuleAssistantService {
  const RuleAssistantService({this.phone, this.authorOpen});

  final Phone? phone;
  final Future<AuthorLink?> Function()? authorOpen;

  Future<AssistFlowResponse> call(AssistFlowRequest request) async {
    // The editor owns its message history and can reuse the original request.
    final outgoing = request.deepCopy();
    try {
      return await withAuthorTicket(
        phone: phone,
        authorOpen: authorOpen,
        noDeviceMessage:
            'The rule assistant needs a relay device. Connect and try again.',
        call: (address, ticket) =>
            _assistAt(address, outgoing..authorTicket = ticket),
      );
    } on GrpcError catch (error) {
      throw FormatException(_assistantError(error.code));
    } on SocketException {
      throw FormatException(_assistantError(StatusCode.unavailable));
    } on TimeoutException {
      throw FormatException(_assistantError(StatusCode.deadlineExceeded));
    }
  }

  Future<AssistFlowResponse> _assistAt(
    String address,
    AssistFlowRequest request,
  ) async {
    final RelayChannel channel;
    try {
      channel = authorChannel(address);
    } on FormatException {
      throw const FormatException('The rule assistant address is invalid.');
    } on StateError {
      throw const FormatException('The rule assistant address is invalid.');
    }
    try {
      return await AuthorServiceClient(channel).assistFlow(
        request,
        options: CallOptions(timeout: const Duration(seconds: 30)),
      );
    } finally {
      await channel.shutdown();
    }
  }
}

String _assistantError(int status) => switch (status) {
  StatusCode.unimplemented =>
    'This server does not support the rule assistant yet.',
  StatusCode.unavailable =>
    'The rule assistant is unavailable. Check your connection and try again.',
  StatusCode.deadlineExceeded =>
    'The rule assistant took too long to respond. Try again.',
  StatusCode.permissionDenied =>
    'This device is not allowed to use the rule assistant.',
  StatusCode.unauthenticated =>
    'The rule assistant could not verify this device. Reconnect and try again.',
  StatusCode.resourceExhausted =>
    'The rule assistant limit has been reached. Try again later.',
  StatusCode.invalidArgument =>
    'The rule assistant could not use this draft or conversation.',
  _ => 'The rule assistant could not respond. Try again.',
};
