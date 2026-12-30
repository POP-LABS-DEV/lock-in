import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_text_field.dart';
import '../../notice_banner.dart';
import '../../section_label.dart' show SectionLabel; // ignore: unused_import
import '../../settings_row.dart';
import '../../type.dart';

class UpstreamEditorSheet extends StatefulWidget {
  const UpstreamEditorSheet({
    super.key,
    required this.isAdd,
    this.initialName = '',
    this.initialConfig = '',
    this.onSave,
    this.onRemove,
    this.onCancel,
    this.onChooseFiles,
  });

  final bool isAdd;
  final String initialName;
  final String initialConfig;
  final Future<void> Function(
    String name,
    String config,
    bool configChanged, {
    bool openVpn,
  })?
  onSave;
  final VoidCallback? onRemove;
  final VoidCallback? onCancel;
  final VoidCallback? onChooseFiles;

  @override
  State<UpstreamEditorSheet> createState() => _UpstreamEditorSheetState();
}

enum _ProfileKind {
  wireGuard('WireGuard'),
  openVpn('OpenVPN');

  const _ProfileKind(this.label);
  final String label;
}

class _UpstreamEditorSheetState extends State<UpstreamEditorSheet> {
  late final TextEditingController _name;
  late _ConfigEditor _editor;
  late _ProfileKind _kind;
  late final String _originalConfig;
  String? _error;

  @override
  void initState() {
    super.initState();
    _name = TextEditingController(text: widget.initialName);
    final config = widget.initialConfig.trim();
    if (config.isEmpty) {
      _kind = _ProfileKind.wireGuard;
      _editor = _WgEditor.empty();
      _originalConfig = '';
    } else if (_isOpenVpnConfig(config)) {
      _kind = _ProfileKind.openVpn;
      _editor = _OpenVpnEditor(config);
      _originalConfig = _editor.serialize();
    } else {
      _kind = _ProfileKind.wireGuard;
      try {
        _editor = _WgEditor.parse(config);
        _originalConfig = _editor.serialize();
      } on FormatException {
        _editor = _WgEditor.empty();
        _originalConfig = '';
        _error = 'This profile could not be read as a WireGuard config.';
      }
    }
  }

  void _selectKind(_ProfileKind kind) {
    if (!widget.isAdd || kind == _kind) return;
    _editor.dispose();
    setState(() {
      _kind = kind;
      _error = null;
      _editor = kind == _ProfileKind.openVpn
          ? _OpenVpnEditor('')
          : _WgEditor.empty();
    });
  }

  @override
  void dispose() {
    _name.dispose();
    _editor.dispose();
    super.dispose();
  }

  bool _isOpenVpnConfig(String config) {
    final lower = config.toLowerCase();
    return lower.contains('dev tun') ||
        lower.contains('remote ') ||
        lower.contains('proto udp') ||
        lower.contains('proto tcp') ||
        lower.contains('<tls-crypt') ||
        lower.contains('<tls-auth');
  }

  Future<void> _save() async {
    final name = _name.text.trim();
    if (name.isEmpty) {
      setState(() => _error = 'Enter a name for this upstream.');
      return;
    }
    try {
      var config = _editor.serialize(validate: true);
      if (widget.isAdd) {
        final commentName = name.replaceAll(RegExp(r'[\r\n]+'), ' ');
        config = '# Name = $commentName\n$config';
      }
      final configChanged = widget.isAdd || config != _originalConfig;
      await widget.onSave?.call(
        name,
        config,
        configChanged,
        openVpn: _kind == _ProfileKind.openVpn,
      );
    } on FormatException catch (error) {
      setState(() => _error = error.message);
    }
  }

  Widget _textField(
    String label,
    TextEditingController controller, {
    String hint = '',
    bool secret = false,
    bool showSecret = false,
    VoidCallback? toggleSecret,
    TextInputType? keyboardType,
  }) {
    return LockinTextField(
      label: label,
      hint: hint,
      controller: controller,
      minLines: 1,
      maxLines: 1,
      obscureText: secret && !showSecret,
      keyboardType: keyboardType,
      autocorrect: false,
      enableSuggestions: false,
      suffixIcon: secret
          ? IconButton(
              tooltip: showSecret ? 'Hide key' : 'Show key',
              onPressed: toggleSecret,
              icon: Icon(showSecret ? Icons.visibility_off : Icons.visibility),
            )
          : null,
    );
  }

  Widget _buildEditor() {
    return _editor.build(context, () => setState(() {}), _textField);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final viewInsets = MediaQuery.viewInsetsOf(context);
    final height = MediaQuery.sizeOf(context).height;
    return Padding(
      padding: EdgeInsets.only(bottom: viewInsets.bottom),
      child: ConstrainedBox(
        constraints: BoxConstraints(
          maxHeight: (height - viewInsets.bottom) * 0.92,
        ),
        child: Material(
          color: palette.surface,
          surfaceTintColor: Colors.transparent,
          elevation: 8,
          shadowColor: const Color(0x99000000),
          shape: RoundedRectangleBorder(
            borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
            side: BorderSide(color: palette.line),
          ),
          clipBehavior: Clip.antiAlias,
          child: SafeArea(
            top: false,
            child: SingleChildScrollView(
              padding: const EdgeInsets.fromLTRB(20, 10, 20, 16),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Center(
                    child: Container(
                      width: 36,
                      height: 4,
                      decoration: BoxDecoration(
                        color: palette.line,
                        borderRadius: BorderRadius.circular(2),
                      ),
                    ),
                  ),
                  const SizedBox(height: 20),
                  Row(
                    children: [
                      const IconBadge(
                        icon: Icons.vpn_lock_outlined,
                        tone: LockinTone.info,
                        tinted: true,
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: Text(
                          widget.isAdd ? 'Add Upstream' : 'Edit Upstream',
                          style: LockinType.title(palette)
                              .copyWith(fontSize: 18),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 16),
                  LockinTextField(
                    label: 'Name',
                    hint: 'Surfshark, Office, etc.',
                    controller: _name,
                    minLines: 1,
                    maxLines: 1,
                  ),
                  const SizedBox(height: 18),
                  if (widget.isAdd) ...[
                    const SectionLabel(text: 'Type'),
                    const SizedBox(height: 8),
                    _ProfileKindPicker(kind: _kind, onChanged: _selectKind),
                    const SizedBox(height: 8),
                    Text(
                      _kind == _ProfileKind.wireGuard
                          ? 'Interface and peer fields. A .conf file works too.'
                          : 'Server, port, and keys. A .ovpn file works too.',
                      style: LockinType.small(palette)
                          .copyWith(color: palette.muted),
                    ),
                    const SizedBox(height: 18),
                  ],
                  if (_kind == _ProfileKind.openVpn) ...[
                    const NoticeBanner(
                      tone: NoticeTone.warning,
                      message:
                          'WIP — OpenVPN live TLS handshake is incomplete. '
                          'It will most likely not work and can cause '
                          'dangerous bugs (broken VPN lockdown or dropped '
                          'network). Do not use unless you know what you are '
                          'doing.',
                    ),
                    const SizedBox(height: 16),
                  ],
                  _buildEditor(),
                  if (widget.isAdd) ...[
                    const SizedBox(height: 4),
                    SettingsRow(
                      icon: Icons.folder_open_outlined,
                      title: 'Choose files instead',
                      subtitle: 'A .conf file, or a .zip of .conf files, or a .ovpn file',
                      onTap: widget.onChooseFiles,
                    ),
                  ],
                  if (_error case final error?) ...[
                    const SizedBox(height: 8),
                    Text(
                      error,
                      style: LockinType.small(palette)
                          .copyWith(color: palette.danger),
                    ),
                  ],
                  const SizedBox(height: 16),
                  if (!widget.isAdd) ...[
                    LockinButton(
                      label: 'Remove',
                      kind: LockinButtonKind.quiet,
                      onPressed: () {
                        widget.onRemove?.call();
                        widget.onCancel?.call();
                      },
                      icon: Icons.delete_outline,
                    ),
                    const SizedBox(height: 8),
                  ],
                  LockinButton(
                    label: 'Save',
                    icon: Icons.check,
                    onPressed: () => _save(),
                  ),
                  const SizedBox(height: 4),
                  LockinButton(
                    label: 'Cancel',
                    kind: LockinButtonKind.quiet,
                    onPressed: widget.onCancel,
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _ProfileKindPicker extends StatelessWidget {
  const _ProfileKindPicker({required this.kind, required this.onChanged});

  final _ProfileKind kind;
  final ValueChanged<_ProfileKind> onChanged;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: palette.surfaceHigh,
        borderRadius: BorderRadius.circular(LockinRadius.control),
      ),
      child: Padding(
        padding: const EdgeInsets.all(4),
        child: Row(
          children: [
            for (final option in _ProfileKind.values)
              Expanded(
                child: _ProfileKindOption(
                  label: option.label,
                  selected: option == kind,
                  onTap: () => onChanged(option),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _ProfileKindOption extends StatelessWidget {
  const _ProfileKindOption({
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Material(
      color: selected ? palette.accent : Colors.transparent,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(10),
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 10),
          child: Text(
            label,
            textAlign: TextAlign.center,
            style: LockinType.body(palette).copyWith(
              color: selected ? palette.onAccent : palette.muted,
              fontWeight: FontWeight.w600,
              fontSize: 13,
            ),
          ),
        ),
      ),
    );
  }
}

abstract class _ConfigEditor {
  void dispose();
  String serialize({bool validate = false});
  Widget build(
    BuildContext context,
    VoidCallback setState,
    Widget Function(
      String,
      TextEditingController, {
      String hint,
      bool secret,
      bool showSecret,
      VoidCallback? toggleSecret,
      TextInputType? keyboardType,
    })
    textField,
  );
}

class _WgEditor implements _ConfigEditor {
  _WgEditor({
    String privateKey = '',
    String address = '',
    String dns = '',
    String mtu = '',
    List<_WgPeerEditor>? peers,
  }) : privateKey = TextEditingController(text: privateKey),
       address = TextEditingController(text: address),
       dns = TextEditingController(text: dns),
       mtu = TextEditingController(text: mtu),
       peers = peers ?? [_WgPeerEditor()];

  final TextEditingController privateKey;
  final TextEditingController address;
  final TextEditingController dns;
  final TextEditingController mtu;
  final List<_WgPeerEditor> peers;
  bool showPrivateKey = false;

  factory _WgEditor.empty() => _WgEditor();

  factory _WgEditor.parse(String text) {
    final values = <String, String>{};
    final peerValues = <Map<String, String>>[];
    String section = '';
    Map<String, String>? peer;

    for (final raw in text.split('\n')) {
      final line = raw.split('#').first.trim();
      if (line.isEmpty) continue;
      if (line.startsWith('[') && line.endsWith(']')) {
        section = line.substring(1, line.length - 1);
        if (section == 'Peer') {
          peer = <String, String>{};
          peerValues.add(peer);
        } else if (section != 'Interface') {
          throw const FormatException(
            'This config has an unsupported section.',
          );
        } else {
          peer = null;
        }
        continue;
      }
      final equals = line.indexOf('=');
      if (equals <= 0) {
        throw const FormatException(
          'This config has a line that cannot be read.',
        );
      }
      final key = line.substring(0, equals).trim();
      final value = line.substring(equals + 1).trim();
      if (section == 'Interface') {
        if (key == 'Address' || key == 'DNS') {
          values[key] = _appendCsv(values[key], value);
        } else if (const {'PrivateKey', 'MTU'}.contains(key)) {
          values[key] = value;
        }
      } else if (section == 'Peer' && peer != null) {
        if (key == 'AllowedIPs') {
          peer[key] = _appendCsv(peer[key], value);
        } else if (const {
          'PublicKey',
          'PresharedKey',
          'Endpoint',
          'PersistentKeepalive',
        }.contains(key)) {
          peer[key] = value;
        }
      } else {
        throw const FormatException(
          'WireGuard fields must be inside a section.',
        );
      }
    }

    final peers = peerValues.map((fields) {
      var endpoint = fields['Endpoint'] ?? '';
      final storedName = endpoint.indexOf('=');
      if (storedName > 0) {
        final configuredHost = endpoint.substring(0, storedName);
        final resolvedEndpoint = endpoint.substring(storedName + 1);
        final colon = resolvedEndpoint.lastIndexOf(':');
        if (colon > 0) {
          endpoint = '$configuredHost${resolvedEndpoint.substring(colon)}';
        }
      }
      return _WgPeerEditor(
        publicKey: fields['PublicKey'] ?? '',
        presharedKey: fields['PresharedKey'] ?? '',
        endpoint: endpoint,
        allowedIps: fields['AllowedIPs'] ?? '',
        keepalive: fields['PersistentKeepalive'] ?? '',
      );
    }).toList();
    if (peers.isEmpty) {
      throw const FormatException('This config has no WireGuard peers.');
    }
    return _WgEditor(
      privateKey: values['PrivateKey'] ?? '',
      address: values['Address'] ?? '',
      dns: values['DNS'] ?? '',
      mtu: values['MTU'] ?? '',
      peers: peers,
    );
  }

  static String _appendCsv(String? old, String value) => [
    old,
    value,
  ].whereType<String>().where((part) => part.isNotEmpty).join(', ');

  void addPeer() => peers.add(_WgPeerEditor());

  void removePeer(int index) {
    peers.removeAt(index).dispose();
  }

  @override
  String serialize({bool validate = false}) {
    final private = privateKey.text.trim();
    if (validate && private.isEmpty) {
      throw const FormatException('Enter the interface private key.');
    }
    final buffer = StringBuffer('[Interface]\nPrivateKey = $private\n');
    _writeCsv(buffer, 'Address', address.text);
    _writeCsv(buffer, 'DNS', dns.text);
    final mtuValue = mtu.text.trim();
    if (mtuValue.isNotEmpty) {
      if (validate && int.tryParse(mtuValue) == null) {
        throw const FormatException('MTU must be a number.');
      }
      buffer.writeln('MTU = $mtuValue');
    }
    for (var i = 0; i < peers.length; i++) {
      final peer = peers[i];
      final publicKeyValue = peer.publicKey.text.trim();
      final endpointValue = peer.endpoint.text.trim();
      if (validate && publicKeyValue.isEmpty) {
        throw FormatException('Enter the public key for peer ${i + 1}.');
      }
      if (validate && endpointValue.isEmpty) {
        throw FormatException('Enter the endpoint for peer ${i + 1}.');
      }
      buffer
        ..write('\n[Peer]\n')
        ..writeln('PublicKey = $publicKeyValue');
      final psk = peer.presharedKey.text.trim();
      if (psk.isNotEmpty) buffer.writeln('PresharedKey = $psk');
      if (endpointValue.isNotEmpty) buffer.writeln('Endpoint = $endpointValue');
      _writeCsv(buffer, 'AllowedIPs', peer.allowedIps.text);
      final keepalive = peer.keepalive.text.trim();
      if (keepalive.isNotEmpty) {
        if (validate && int.tryParse(keepalive) == null) {
          throw FormatException(
            'Keepalive for peer ${i + 1} must be a number.',
          );
        }
        buffer.writeln('PersistentKeepalive = $keepalive');
      }
    }
    return buffer.toString().trim();
  }

  static void _writeCsv(StringBuffer buffer, String key, String text) {
    final values = text
        .split(',')
        .map((part) => part.trim())
        .where((part) => part.isNotEmpty)
        .toList();
    if (values.isNotEmpty) buffer.writeln('$key = ${values.join(', ')}');
  }

  @override
  void dispose() {
    privateKey.dispose();
    address.dispose();
    dns.dispose();
    mtu.dispose();
    for (final peer in peers) {
      peer.dispose();
    }
  }

  @override
  Widget build(
    BuildContext context,
    VoidCallback setState,
    Widget Function(
      String,
      TextEditingController, {
      String hint,
      bool secret,
      bool showSecret,
      VoidCallback? toggleSecret,
      TextInputType? keyboardType,
    })
    textField,
  ) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SectionLabel(text: 'Interface'),
        const SizedBox(height: 8),
        textField(
          'Private key',
          privateKey,
          secret: true,
          showSecret: showPrivateKey,
          toggleSecret: () {
            showPrivateKey = !showPrivateKey;
            setState();
          },
        ),
        const SizedBox(height: 8),
        textField(
          'Address',
          address,
          hint: '10.0.0.2/32',
          keyboardType: TextInputType.text,
        ),
        const SizedBox(height: 8),
        textField(
          'DNS servers',
          dns,
          hint: '1.1.1.1, 1.0.0.1',
          keyboardType: TextInputType.text,
        ),
        const SizedBox(height: 8),
        textField(
          'MTU (optional)',
          mtu,
          hint: 'Leave blank for the default',
          keyboardType: TextInputType.number,
        ),
        const SizedBox(height: 18),
        for (var i = 0; i < peers.length; i++) ...[
          if (i > 0) const SizedBox(height: 16),
          _buildPeerEditor(i, context, setState, textField),
        ],
        Align(
          alignment: Alignment.centerLeft,
          child: TextButton.icon(
            onPressed: () {
              addPeer();
              setState();
            },
            icon: const Icon(Icons.add),
            label: const Text('Add peer'),
          ),
        ),
      ],
    );
  }

  Widget _buildPeerEditor(
    int index,
    BuildContext context,
    VoidCallback setState,
    Widget Function(
      String,
      TextEditingController, {
      String hint,
      bool secret,
      bool showSecret,
      VoidCallback? toggleSecret,
      TextInputType? keyboardType,
    })
    textField,
  ) {
    final peer = peers[index];
    final palette = LockinPalette.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Expanded(child: SectionLabel(text: 'Peer ${index + 1}')),
            if (peers.length > 1)
              IconButton(
                tooltip: 'Remove peer ${index + 1}',
                onPressed: () {
                  removePeer(index);
                  setState();
                },
                icon: Icon(Icons.delete_outline, color: palette.danger),
              ),
          ],
        ),
        textField('Public key', peer.publicKey),
        const SizedBox(height: 8),
        textField(
          'Preshared key (optional)',
          peer.presharedKey,
          secret: true,
          showSecret: peer.showPresharedKey,
          toggleSecret: () {
            peer.showPresharedKey = !peer.showPresharedKey;
            setState();
          },
        ),
        const SizedBox(height: 8),
        textField(
          'Endpoint',
          peer.endpoint,
          hint: 'vpn.example.com:51820',
          keyboardType: TextInputType.url,
        ),
        const SizedBox(height: 8),
        textField(
          'Allowed IPs',
          peer.allowedIps,
          hint: '0.0.0.0/0, ::/0',
          keyboardType: TextInputType.text,
        ),
        const SizedBox(height: 8),
        textField(
          'Persistent keepalive (seconds)',
          peer.keepalive,
          hint: '25',
          keyboardType: TextInputType.number,
        ),
      ],
    );
  }
}

class _WgPeerEditor {
  _WgPeerEditor({
    String publicKey = '',
    String presharedKey = '',
    String endpoint = '',
    String allowedIps = '',
    String keepalive = '',
  }) : publicKey = TextEditingController(text: publicKey),
       presharedKey = TextEditingController(text: presharedKey),
       endpoint = TextEditingController(text: endpoint),
       allowedIps = TextEditingController(text: allowedIps),
       keepalive = TextEditingController(text: keepalive);

  final TextEditingController publicKey;
  final TextEditingController presharedKey;
  final TextEditingController endpoint;
  final TextEditingController allowedIps;
  final TextEditingController keepalive;
  bool showPresharedKey = false;

  void dispose() {
    publicKey.dispose();
    presharedKey.dispose();
    endpoint.dispose();
    allowedIps.dispose();
    keepalive.dispose();
  }
}

enum _OvpnProto { udp, tcp }

enum _TlsKind {
  none('None'),
  crypt('TLS-crypt'),
  auth('TLS-auth'),
  cryptV2('Crypt v2');

  const _TlsKind(this.label);
  final String label;

  String get tag => switch (this) {
    _TlsKind.none => '',
    _TlsKind.crypt => 'tls-crypt',
    _TlsKind.auth => 'tls-auth',
    _TlsKind.cryptV2 => 'tls-crypt-v2',
  };
}

class _OpenVpnEditor implements _ConfigEditor {
  _OpenVpnEditor(String raw) {
    final draft = _readOvpn(raw);
    remote = TextEditingController(text: draft.remote);
    port = TextEditingController(text: draft.port);
    proto = draft.proto;
    user = TextEditingController(text: draft.user);
    pass = TextEditingController(text: draft.pass);
    dns = TextEditingController(text: draft.dns);
    mtu = TextEditingController(text: draft.mtu);
    ca = TextEditingController(text: draft.ca);
    cert = TextEditingController(text: draft.cert);
    key = TextEditingController(text: draft.key);
    tls = TextEditingController(text: draft.tls);
    tlsKind = draft.tlsKind;
    keyDirection = TextEditingController(text: draft.keyDirection);
    hadUserPass = draft.hadUserPass;
    extraLines = draft.extraLines;
    extraBlocks = draft.extraBlocks;
  }

  late final TextEditingController remote;
  late final TextEditingController port;
  late _OvpnProto proto;
  late final TextEditingController user;
  late final TextEditingController pass;
  late final TextEditingController dns;
  late final TextEditingController mtu;
  late final TextEditingController ca;
  late final TextEditingController cert;
  late final TextEditingController key;
  late final TextEditingController tls;
  late _TlsKind tlsKind;
  late final TextEditingController keyDirection;
  late final bool hadUserPass;
  late final List<String> extraLines;
  late final List<String> extraBlocks;
  bool showPass = false;

  @override
  void dispose() {
    remote.dispose();
    port.dispose();
    user.dispose();
    pass.dispose();
    dns.dispose();
    mtu.dispose();
    ca.dispose();
    cert.dispose();
    key.dispose();
    tls.dispose();
    keyDirection.dispose();
  }

  @override
  String serialize({bool validate = false}) {
    final host = remote.text.trim();
    var portValue = port.text.trim();
    if (validate && host.isEmpty) {
      throw const FormatException('Enter the remote server.');
    }
    if (portValue.isEmpty) portValue = '1194';
    final portNumber = int.tryParse(portValue);
    if (validate &&
        (portNumber == null || portNumber < 1 || portNumber > 65535)) {
      throw const FormatException('Port must be a number from 1 to 65535.');
    }
    final userValue = user.text.trim();
    final passValue = pass.text;
    if (validate && userValue.isEmpty != passValue.isEmpty) {
      throw const FormatException('Enter both the username and the password.');
    }
    final caValue = _unwrapPem(ca.text);
    final certValue = _unwrapPem(cert.text);
    final keyValue = _unwrapPem(key.text);
    if (validate && caValue.isEmpty) {
      throw const FormatException('Enter the CA certificate.');
    }
    if (validate && certValue.isEmpty != keyValue.isEmpty) {
      throw const FormatException(
        'Enter both the client certificate and the client key.',
      );
    }
    final tlsValue = _unwrapPem(tls.text);
    if (validate && tlsKind != _TlsKind.none && tlsValue.isEmpty) {
      throw const FormatException('Enter the TLS key.');
    }
    final mtuValue = mtu.text.trim();
    if (validate && mtuValue.isNotEmpty && int.tryParse(mtuValue) == null) {
      throw const FormatException('MTU must be a number.');
    }
    final direction = keyDirection.text.trim();
    if (validate &&
        tlsKind == _TlsKind.auth &&
        direction.isNotEmpty &&
        direction != '0' &&
        direction != '1') {
      throw const FormatException('Key direction must be 0 or 1.');
    }

    final buffer = StringBuffer()
      ..writeln('client')
      ..writeln('dev tun')
      ..writeln('proto ${proto == _OvpnProto.tcp ? 'tcp' : 'udp'}');
    if (host.isNotEmpty) buffer.writeln('remote $host $portValue');
    if (hadUserPass || userValue.isNotEmpty || passValue.isNotEmpty) {
      buffer.writeln('auth-user-pass');
    }
    if (mtuValue.isNotEmpty) buffer.writeln('tun-mtu $mtuValue');
    for (final server in dns.text.split(',')) {
      final value = server.trim();
      if (value.isNotEmpty) buffer.writeln('dhcp-option DNS $value');
    }
    if (tlsKind == _TlsKind.auth && direction.isNotEmpty) {
      buffer.writeln('key-direction $direction');
    }
    for (final line in extraLines) {
      buffer.writeln(line);
    }
    for (final block in extraBlocks) {
      buffer.writeln(block);
    }
    _writeBlock(buffer, 'ca', caValue);
    _writeBlock(buffer, 'cert', certValue);
    _writeBlock(buffer, 'key', keyValue);
    if (tlsKind != _TlsKind.none && tlsValue.isNotEmpty) {
      _writeBlock(buffer, tlsKind.tag, tlsValue);
    }
    var text = buffer.toString().trim();
    if (userValue.isNotEmpty && passValue.isNotEmpty) {
      text = '$text\n<lockin-auth>\n$userValue\n$passValue\n</lockin-auth>';
    }
    return text;
  }

  static void _writeBlock(StringBuffer buffer, String tag, String body) {
    if (body.isEmpty) return;
    buffer
      ..writeln('<$tag>')
      ..writeln(body)
      ..writeln('</$tag>');
  }

  @override
  Widget build(
    BuildContext context,
    VoidCallback setState,
    Widget Function(
      String,
      TextEditingController, {
      String hint,
      bool secret,
      bool showSecret,
      VoidCallback? toggleSecret,
      TextInputType? keyboardType,
    })
    textField,
  ) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SectionLabel(text: 'Server'),
        const SizedBox(height: 8),
        textField(
          'Remote',
          remote,
          hint: 'vpn.example.com',
          keyboardType: TextInputType.url,
        ),
        const SizedBox(height: 8),
        textField(
          'Port',
          port,
          hint: '1194',
          keyboardType: TextInputType.number,
        ),
        const SizedBox(height: 8),
        _SegmentedChoice(
          labels: const ['UDP', 'TCP'],
          selected: proto == _OvpnProto.udp ? 0 : 1,
          onChanged: (index) {
            proto = index == 0 ? _OvpnProto.udp : _OvpnProto.tcp;
            setState();
          },
        ),
        const SizedBox(height: 8),
        textField('Username', user, hint: 'Only if the server asks'),
        const SizedBox(height: 8),
        textField(
          'Password',
          pass,
          secret: true,
          showSecret: showPass,
          toggleSecret: () {
            showPass = !showPass;
            setState();
          },
        ),
        const SizedBox(height: 8),
        textField(
          'DNS servers',
          dns,
          hint: '1.1.1.1, 1.0.0.1',
          keyboardType: TextInputType.text,
        ),
        const SizedBox(height: 8),
        textField(
          'MTU (optional)',
          mtu,
          hint: 'Leave blank for the default',
          keyboardType: TextInputType.number,
        ),
        const SizedBox(height: 18),
        const SectionLabel(text: 'Keys'),
        const SizedBox(height: 8),
        _pemField('CA certificate', ca, 'Paste the CA PEM'),
        const SizedBox(height: 8),
        _pemField('Client certificate', cert, 'Optional client certificate'),
        const SizedBox(height: 8),
        _pemField('Client key', key, 'Optional client private key'),
        const SizedBox(height: 12),
        const SectionLabel(text: 'TLS key'),
        const SizedBox(height: 8),
        _SegmentedChoice(
          labels: [for (final kind in _TlsKind.values) kind.label],
          selected: tlsKind.index,
          onChanged: (index) {
            tlsKind = _TlsKind.values[index];
            setState();
          },
        ),
        if (tlsKind != _TlsKind.none) ...[
          const SizedBox(height: 8),
          _pemField('TLS key', tls, 'Paste the ${tlsKind.label} key'),
        ],
        if (tlsKind == _TlsKind.auth) ...[
          const SizedBox(height: 8),
          textField(
            'Key direction',
            keyDirection,
            hint: '0 or 1',
            keyboardType: TextInputType.number,
          ),
        ],
      ],
    );
  }

  Widget _pemField(
    String label,
    TextEditingController controller,
    String hint,
  ) {
    return LockinTextField(
      label: label,
      hint: hint,
      controller: controller,
      minLines: 3,
      maxLines: 6,
      keyboardType: TextInputType.multiline,
    );
  }
}

class _OvpnDraft {
  const _OvpnDraft({
    required this.remote,
    required this.port,
    required this.proto,
    required this.user,
    required this.pass,
    required this.dns,
    required this.mtu,
    required this.ca,
    required this.cert,
    required this.key,
    required this.tls,
    required this.tlsKind,
    required this.keyDirection,
    required this.hadUserPass,
    required this.extraLines,
    required this.extraBlocks,
  });

  final String remote;
  final String port;
  final _OvpnProto proto;
  final String user;
  final String pass;
  final String dns;
  final String mtu;
  final String ca;
  final String cert;
  final String key;
  final String tls;
  final _TlsKind tlsKind;
  final String keyDirection;
  final bool hadUserPass;
  final List<String> extraLines;
  final List<String> extraBlocks;
}

class _OvpnBlock {
  const _OvpnBlock(this.tag, this.body);
  final String tag;
  final String body;
}

_OvpnDraft _readOvpn(String raw) {
  final auth = _takeLockinAuth(raw);
  final blocks = _takeBlocks(auth.profile);
  var remote = '';
  var port = '';
  var proto = _OvpnProto.udp;
  var hadUserPass = false;
  final dns = <String>[];
  var mtu = '';
  var keyDirection = '';
  final extraLines = <String>[];
  var sawRemote = false;

  for (final line in blocks.rest.split('\n')) {
    final trimmed = line.trim();
    if (trimmed.isEmpty) continue;
    if (trimmed.startsWith('#') || trimmed.startsWith(';')) {
      if (!trimmed.toLowerCase().startsWith('# name =')) {
        extraLines.add(trimmed);
      }
      continue;
    }
    final tokens = trimmed.split(RegExp(r'\s+'));
    final head = tokens.first.toLowerCase();
    switch (head) {
      case 'client':
      case 'dev':
        break;
      case 'proto':
        final value = tokens.length > 1 ? tokens[1].toLowerCase() : '';
        proto = value.startsWith('tcp') ? _OvpnProto.tcp : _OvpnProto.udp;
      case 'remote':
        if (!sawRemote && tokens.length > 1) {
          sawRemote = true;
          remote = tokens[1];
          if (tokens.length > 2) port = tokens[2];
          if (tokens.length > 3 && tokens[3].toLowerCase().startsWith('tcp')) {
            proto = _OvpnProto.tcp;
          }
        } else {
          extraLines.add(trimmed);
        }
      case 'auth-user-pass':
        hadUserPass = true;
      case 'tun-mtu':
        if (tokens.length > 1) mtu = tokens[1];
      case 'dhcp-option':
        if (tokens.length > 2 && tokens[1].toLowerCase() == 'dns') {
          dns.add(tokens[2]);
        } else {
          extraLines.add(trimmed);
        }
      case 'key-direction':
        if (tokens.length > 1) keyDirection = tokens[1];
      default:
        extraLines.add(trimmed);
    }
  }

  final byTag = <String, String>{};
  for (final block in blocks.blocks) {
    byTag.putIfAbsent(block.tag, () => block.body);
  }
  var tlsKind = _TlsKind.none;
  var tls = '';
  if (byTag.containsKey('tls-crypt-v2')) {
    tlsKind = _TlsKind.cryptV2;
    tls = byTag['tls-crypt-v2'] ?? '';
  } else if (byTag.containsKey('tls-crypt')) {
    tlsKind = _TlsKind.crypt;
    tls = byTag['tls-crypt'] ?? '';
  } else if (byTag.containsKey('tls-auth')) {
    tlsKind = _TlsKind.auth;
    tls = byTag['tls-auth'] ?? '';
  }
  final extraBlocks = <String>[];
  var consumedTls = tlsKind == _TlsKind.none;
  for (final block in blocks.blocks) {
    if (const {'ca', 'cert', 'key', 'lockin-auth'}.contains(block.tag)) {
      continue;
    }
    if (!consumedTls && block.tag == tlsKind.tag) {
      consumedTls = true;
      continue;
    }
    final body = block.body.trim();
    extraBlocks.add('<${block.tag}>\n$body\n</${block.tag}>');
  }

  return _OvpnDraft(
    remote: remote,
    port: port,
    proto: proto,
    user: auth.user,
    pass: auth.pass,
    dns: dns.join(', '),
    mtu: mtu,
    ca: byTag['ca'] ?? '',
    cert: byTag['cert'] ?? '',
    key: byTag['key'] ?? '',
    tls: tls,
    tlsKind: tlsKind,
    keyDirection: keyDirection,
    hadUserPass: hadUserPass,
    extraLines: extraLines,
    extraBlocks: extraBlocks,
  );
}

({String profile, String user, String pass}) _takeLockinAuth(String raw) {
  const start = '<lockin-auth>';
  const end = '</lockin-auth>';
  final lower = raw.toLowerCase();
  final at = lower.indexOf(start);
  if (at < 0) return (profile: raw, user: '', pass: '');
  final bodyAt = at + start.length;
  final endAt = lower.indexOf(end, bodyAt);
  if (endAt < 0) return (profile: raw, user: '', pass: '');
  final lines = raw.substring(bodyAt, endAt).trim().split('\n');
  final user = lines.isEmpty ? '' : lines.first.trim();
  final pass = lines.length < 2 ? '' : lines[1].trim();
  final profile = '${raw.substring(0, at)}${raw.substring(endAt + end.length)}'
      .trim();
  return (profile: profile, user: user, pass: pass);
}

({String rest, List<_OvpnBlock> blocks}) _takeBlocks(String text) {
  final rest = StringBuffer();
  final blocks = <_OvpnBlock>[];
  String? tag;
  final body = StringBuffer();
  for (final line in text.split('\n')) {
    final trimmed = line.trim();
    if (tag != null) {
      if (trimmed.toLowerCase() == '</$tag>') {
        blocks.add(_OvpnBlock(tag, body.toString().trim()));
        tag = null;
        body.clear();
      } else {
        body.writeln(line.trimRight());
      }
    } else if (trimmed.startsWith('<') &&
        trimmed.endsWith('>') &&
        !trimmed.startsWith('</') &&
        !trimmed.contains(' ')) {
      tag = trimmed.substring(1, trimmed.length - 1).trim().toLowerCase();
    } else {
      rest.writeln(line);
    }
  }
  if (tag != null) {
    rest.writeln('<$tag>');
    rest.write(body.toString());
  }
  return (rest: rest.toString(), blocks: blocks);
}

String _unwrapPem(String raw) {
  var text = raw.trim();
  text = text.replaceFirst(
    RegExp(r'^<[a-z0-9-]+>\s*', caseSensitive: false),
    '',
  );
  text = text.replaceFirst(
    RegExp(r'\s*</[a-z0-9-]+>$', caseSensitive: false),
    '',
  );
  return text.trim();
}

class _SegmentedChoice extends StatelessWidget {
  const _SegmentedChoice({
    required this.labels,
    required this.selected,
    required this.onChanged,
  });

  final List<String> labels;
  final int selected;
  final ValueChanged<int> onChanged;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: palette.surfaceHigh,
        borderRadius: BorderRadius.circular(LockinRadius.control),
      ),
      child: Padding(
        padding: const EdgeInsets.all(4),
        child: Row(
          children: [
            for (var i = 0; i < labels.length; i++)
              Expanded(
                child: _ProfileKindOption(
                  label: labels[i],
                  selected: i == selected,
                  onTap: () => onChanged(i),
                ),
              ),
          ],
        ),
      ),
    );
  }
}
