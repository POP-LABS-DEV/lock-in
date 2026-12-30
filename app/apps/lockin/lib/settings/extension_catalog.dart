import 'dart:convert';

import 'package:lockin_proto/lockin_proto.dart';

const extensionCatalogAsset = 'assets/extensions.json';
const packConfigType = 'lockin.extension.v1.ExtensionPack';
const adultScreenId = 'lock-in.extension.vision.adult';
const adultScreenConfigType = 'lockin.extension.v1.AdultScreenInstall';
const namidaExtensionId = 'lock-in.extension.com.msob7y.namida';
const namidaConfigType = 'lockin.extension.v1.NamidaInstall';
const namidaPackageId = 'com.msob7y.namida';
const externalCompanionConfigType =
    'lockin.extension.v1.ExternalCompanionConfig';

/// Extensions that are work-in-progress / untested / partial and must carry a
/// visible WIP warning in the UI.
const wipExtensionNotes = <String, String>{
  'lock-in.extension.social.instagram': 'In-app Instagram blocking has not been live-verified on real Android or Web targets.',
  'lock-in.extension.social.youtube': 'In-app YouTube blocking and web controls have not been live-verified on real Android or Web targets.',
  'lock-in.extension.social.discord': 'In-app Discord blocking and voice call signals have not been live-verified on real Android or Web targets.',
  'lock-in.extension.calendar': 'Half-baked across platforms; Linux desktop only writes a local file and does not sync shared Actuals.',
  'lock-in.extension.driving': 'GPS speed and limit rules are experimental; distracted driving detection is stubbed.',
  namidaExtensionId: 'Partial integration requiring Shizuku; accessibility and vision fallbacks are not implemented.',
  'lock-in.extension.wearable': 'Experimental Wear OS companion; not broadly tested across watch hardware.',
  'lock-in.extension.download_protection': 'Experimental download and MediaStore scanner; may miss files or false-positive.',
  'lock-in.extension.health_connect':
      'Experimental Health Connect signal rules; not broadly verified.',
};

bool isWipExtension(String id) => wipExtensionNotes.containsKey(id);

String wipExtensionNote(String id) => wipExtensionNotes[id] ?? '';

class CatalogEntry {
  const CatalogEntry({required this.manifest, required this.pack});

  final ExtensionManifest manifest;
  final ExtensionPack pack;
}

List<CatalogEntry> catalogEntries(String json) {
  final decoded = jsonDecode(json);
  if (decoded is! Map<String, dynamic>) return const [];
  final rows = decoded['extensions'];
  if (rows is! List<dynamic>) return const [];
  return [
    for (final row in rows)
      if (row is Map<String, dynamic>) _entry(row),
  ];
}

CatalogEntry _entry(Map<String, dynamic> row) {
  final selectors = row['selectors'];
  final permissions = row['permissions'];
  final surfaces = row['surfaces'];
  final choices = row['choices'];
  final entityExtractors = row['entity_extractors'];
  final rowHideRules = row['row_hide_rules'];
  final notificationPatterns = row['notification_patterns'];
  final elements = row['elements'];
  final webEntityRules = row['web_entity_rules'];
  final webControls = row['web_controls'];
  final callSignals = row['call_signals'];
  return CatalogEntry(
    manifest: ExtensionManifest(
      id: _text(row['id']),
      version: _text(row['version']),
      displayName: _text(row['display_name']),
      description: _text(row['description']),
      origin: _origin(_text(row['origin'])),
      extensionClass: _class(_text(row['class'])),
      configType: _text(row['config_type']).isEmpty
          ? packConfigType
          : _text(row['config_type']),
      permissions: [
        for (final item in permissions is List ? permissions : const [])
          _text(item),
      ],
      selectors: [
        for (final item in selectors is List ? selectors : const [])
          if (item is Map<String, dynamic>)
            SelectorSpec(
              kind: _text(item['kind']),
              displayName: _text(item['display_name']),
              match: _match(_text(item['match'])),
              keyExample: _text(item['key_example']),
            ),
      ],
      actuators: _actuators(row['actuators']),
      signals: _signals(row['signals']),
    ),
    pack: ExtensionPack(
      packageIds: _strings(row['package_ids']),
      choices: [
        for (final item in choices is List ? choices : const [])
          if (item is Map<String, dynamic>)
            ExtensionChoice(
              key: _text(item['key']),
              label: _text(item['label']),
            ),
      ],
      surfaces: [
        for (final item in surfaces is List ? surfaces : const [])
          if (item is Map<String, dynamic>) _surface(item),
      ],
      entityExtractors: [
        for (final item
            in entityExtractors is List ? entityExtractors : const [])
          if (item is Map<String, dynamic>) _entityExtractor(item),
      ],
      rowHideRules: [
        for (final item in rowHideRules is List ? rowHideRules : const [])
          if (item is Map<String, dynamic>) _rowHideRule(item),
      ],
      notificationPatterns: [
        for (final item
            in notificationPatterns is List ? notificationPatterns : const [])
          if (item is Map<String, dynamic>) _notificationPattern(item),
      ],
      webHosts: _strings(row['web_hosts']),
      elements: [
        for (final item in elements is List ? elements : const [])
          if (item is Map<String, dynamic>) _inlineElement(item),
      ],
      webEntityRules: [
        for (final item in webEntityRules is List ? webEntityRules : const [])
          if (item is Map<String, dynamic>) _webEntityRule(item),
      ],
      webControls: [
        for (final item in webControls is List ? webControls : const [])
          if (item is Map<String, dynamic>) _webControl(item),
      ],
      callSignals: [
        for (final item in callSignals is List ? callSignals : const [])
          if (item is Map<String, dynamic>) _callSignal(item),
      ],
      defaultRedirectSurface: _text(row['default_redirect_surface']),
      priorityViewIdHints: _strings(row['priority_view_id_hints']),
    ),
  );
}

EntityExtractor _entityExtractor(Map<String, dynamic> row) {
  return EntityExtractor(
    selectorKind: _text(row['selector_kind']),
    requiredSurfaceKeys: _strings(row['required_surface_keys']),
    viewIds: _strings(row['view_ids']),
    readContentDesc: row['read_content_desc'] == true,
    stripPrefix: _text(row['strip_prefix']),
    ignoreValues: _strings(row['ignore_values']),
  );
}

RowHideRule _rowHideRule(Map<String, dynamic> row) {
  return RowHideRule(
    surfaceKey: _text(row['surface_key']),
    rowViewIds: _strings(row['row_view_ids']),
    afterAnchorText: _text(row['after_anchor_text']),
    minHeight: row['min_height'] is int ? row['min_height'] as int : 0,
    maxHeight: row['max_height'] is int ? row['max_height'] as int : 0,
    entityKind: _text(row['entity_kind']),
    keepTextContains: _strings(row['keep_text_contains']),
    keepWhenSurfaceExcepted: _text(row['keep_when_surface_excepted']),
  );
}

NotificationRulePattern _notificationPattern(Map<String, dynamic> row) {
  return NotificationRulePattern(
    categoryKey: _text(row['category_key']),
    displayName: _text(row['display_name']),
    channelIds: _strings(row['channel_ids']),
    textContains: _strings(row['text_contains']),
    extractSender: row['extract_sender'] == true,
  );
}

GuardedSurfacePattern _surface(Map<String, dynamic> row) {
  final navEdges = row['nav_edges'];
  return GuardedSurfacePattern(
    key: _text(row['key']),
    displayName: _text(row['display_name']),
    matchText: _strings(row['match_text']),
    matchViewIds: _strings(row['match_view_ids']),
    activityClasses: _strings(row['activity_classes']),
    selectedViewIds: _strings(row['selected_view_ids']),
    excludeViewIds: _strings(row['exclude_view_ids']),
    excludeText: _strings(row['exclude_text']),
    requireVisible: row['require_visible'] == true,
    hideViewIds: _strings(row['hide_view_ids']),
    redirectViewIds: _strings(row['redirect_view_ids']),
    redirectBack: row['redirect_back'] == true,
    webPathPrefixes: _strings(row['web_path_prefixes']),
    webHideSelectors: _strings(row['web_hide_selectors']),
    group: _text(row['group']),
    isModal: row['is_modal'] == true,
    webCanonicalUrl: _text(row['web_canonical_url']),
    navEdges: [
      for (final item in navEdges is List ? navEdges : const [])
        if (item is Map<String, dynamic>) _navEdge(item),
    ],
    deepLinkUris: _strings(row['deep_link_uris']),
    allowAsRedirectTarget: row['allow_as_redirect_target'] == true,
  );
}

NavEdge _navEdge(Map<String, dynamic> row) {
  return NavEdge(
    toSurface: _text(row['to_surface']),
    action: _navActionKind(_text(row['action'])),
    target: _text(row['target']),
    cost: row['cost'] is int ? row['cost'] as int : 0,
  );
}

NavActionKind _navActionKind(String name) {
  return switch (name.trim().toLowerCase()) {
    'click_view_id' => NavActionKind.NAV_ACTION_KIND_CLICK_VIEW_ID,
    'click_content_desc' => NavActionKind.NAV_ACTION_KIND_CLICK_CONTENT_DESC,
    'back' => NavActionKind.NAV_ACTION_KIND_BACK,
    'swipe_left' => NavActionKind.NAV_ACTION_KIND_SWIPE_LEFT,
    'swipe_right' => NavActionKind.NAV_ACTION_KIND_SWIPE_RIGHT,
    'deep_link' => NavActionKind.NAV_ACTION_KIND_DEEP_LINK,
    'web_url' => NavActionKind.NAV_ACTION_KIND_WEB_URL,
    _ => NavActionKind.NAV_ACTION_KIND_UNSPECIFIED,
  };
}

InlineElementPattern _inlineElement(Map<String, dynamic> row) {
  return InlineElementPattern(
    key: _text(row['key']),
    displayName: _text(row['display_name']),
    group: _text(row['group']),
    requiredSurfaceKeys: _strings(row['required_surface_keys']),
    matchViewIds: _strings(row['match_view_ids']),
    matchText: _strings(row['match_text']),
    ancestorViewIds: _strings(row['ancestor_view_ids']),
    ancestorClassNames: _strings(row['ancestor_class_names']),
    minHeight: row['min_height'] is int ? row['min_height'] as int : 0,
    maxHeight: row['max_height'] is int ? row['max_height'] as int : 0,
    nudgeScroll: row['nudge_scroll'] == true,
    webHideSelectors: _strings(row['web_hide_selectors']),
    webAncestorSelector: _text(row['web_ancestor_selector']),
    webMatchText: _strings(row['web_match_text']),
    legacySurfaceKey: _text(row['legacy_surface_key']),
  );
}

WebEntityRule _webEntityRule(Map<String, dynamic> row) {
  return WebEntityRule(
    selectorKind: _text(row['selector_kind']),
    hosts: _strings(row['hosts']),
    requiredSurfaceKeys: _strings(row['required_surface_keys']),
    urlPathRegex: _text(row['url_path_regex']),
    captureGroup: row['capture_group'] is int ? row['capture_group'] as int : 0,
    domSelectors: _strings(row['dom_selectors']),
    domAttr: _text(row['dom_attr']),
    domValueRegex: _text(row['dom_value_regex']),
    stripPrefix: _text(row['strip_prefix']),
    ignoreValues: _strings(row['ignore_values']),
    emitUnknownOnSurface: row['emit_unknown_on_surface'] == true,
  );
}

WebControlPattern _webControl(Map<String, dynamic> row) {
  final rawParams = row['params'];
  final params = <String, String>{};
  if (rawParams is Map) {
    for (final entry in rawParams.entries) {
      if (entry.key is String && entry.value is String) {
        params[entry.key as String] = entry.value as String;
      }
    }
  }
  return WebControlPattern(
    key: _text(row['key']),
    displayName: _text(row['display_name']),
    description: _text(row['description']),
    controlKind: _webControlKind(_text(row['control_kind'])),
    hosts: _strings(row['hosts']),
    surfaceKeys: _strings(row['surface_keys']),
    params: params.entries,
  );
}

WebControlKind _webControlKind(String name) {
  return switch (name.trim().toLowerCase()) {
    'disable_autoplay' => WebControlKind.WEB_CONTROL_KIND_DISABLE_AUTOPLAY,
    'rewrite_url_prefix' => WebControlKind.WEB_CONTROL_KIND_REWRITE_URL_PREFIX,
    'force_audio_only' => WebControlKind.WEB_CONTROL_KIND_FORCE_AUDIO_ONLY,
    'pause_media' => WebControlKind.WEB_CONTROL_KIND_PAUSE_MEDIA,
    'hide_thumbnails' => WebControlKind.WEB_CONTROL_KIND_HIDE_THUMBNAILS,
    'mute_previews' => WebControlKind.WEB_CONTROL_KIND_MUTE_PREVIEWS,
    'force_restricted_mode' =>
      WebControlKind.WEB_CONTROL_KIND_FORCE_RESTRICTED_MODE,
    _ => WebControlKind.WEB_CONTROL_KIND_UNSPECIFIED,
  };
}

CallSignalPattern _callSignal(Map<String, dynamic> row) {
  return CallSignalPattern(
    signalPrefix: _text(row['signal_prefix']),
    notificationChannelIds: _strings(row['notification_channel_ids']),
    notificationTextContains: _strings(row['notification_text_contains']),
    ongoingOnly: row['ongoing_only'] == true,
    foregroundViewIds: _strings(row['foreground_view_ids']),
    foregroundTextContains: _strings(row['foreground_text_contains']),
    targetViewIds: _strings(row['target_view_ids']),
    webHosts: _strings(row['web_hosts']),
    webActiveSelectors: _strings(row['web_active_selectors']),
    webTargetSelectors: _strings(row['web_target_selectors']),
  );
}

List<ActuatorKind> _actuators(Object? value) {
  if (value is! List) return const [];
  return [for (final item in value) ?_actuator(_text(item))];
}

ActuatorKind? _actuator(String name) {
  return switch (name) {
    'overlay' => ActuatorKind.ACTUATOR_KIND_OVERLAY,
    'suspend_app' => ActuatorKind.ACTUATOR_KIND_SUSPEND_APP,
    'network_drop' => ActuatorKind.ACTUATOR_KIND_NETWORK_DROP,
    'hide_surface' => ActuatorKind.ACTUATOR_KIND_HIDE_SURFACE,
    'redirect' => ActuatorKind.ACTUATOR_KIND_REDIRECT,
    'notify' => ActuatorKind.ACTUATOR_KIND_NOTIFY,
    'browser_page' => ActuatorKind.ACTUATOR_KIND_BROWSER_PAGE,
    'display_filter' => ActuatorKind.ACTUATOR_KIND_DISPLAY_FILTER,
    _ => null,
  };
}

List<SignalSpec> _signals(Object? value) {
  if (value is! List) return const [];
  return [
    for (final item in value)
      if (item is Map<String, dynamic>)
        SignalSpec(
          id: _text(item['id']),
          displayName: _text(item['display_name']),
          description: _text(item['description']),
          type: _valueType(_text(item['type'])),
          unit: _text(item['unit']),
          keyed: item['keyed'] == true,
          operators: _operators(item['operators']),
        ),
  ];
}

List<ComparisonOp> _operators(Object? value) {
  if (value is! List) return const [];
  return [for (final item in value) ?_comparisonOp(_text(item))];
}

ComparisonOp? _comparisonOp(String name) {
  return switch (name) {
    'eq' => ComparisonOp.COMPARISON_OP_EQ,
    'ne' => ComparisonOp.COMPARISON_OP_NE,
    'lt' => ComparisonOp.COMPARISON_OP_LT,
    'le' => ComparisonOp.COMPARISON_OP_LE,
    'gt' => ComparisonOp.COMPARISON_OP_GT,
    'ge' => ComparisonOp.COMPARISON_OP_GE,
    'contains' => ComparisonOp.COMPARISON_OP_CONTAINS,
    _ => null,
  };
}

ValueType _valueType(String name) {
  return switch (name) {
    'int' => ValueType.VALUE_TYPE_INT,
    'double' => ValueType.VALUE_TYPE_DOUBLE,
    'string' => ValueType.VALUE_TYPE_STRING,
    'bool' => ValueType.VALUE_TYPE_BOOL,
    _ => ValueType.VALUE_TYPE_UNSPECIFIED,
  };
}

List<String> _strings(Object? value) {
  if (value is! List) return const [];
  return [for (final item in value) _text(item)];
}

String _text(Object? value) => value is String ? value : '';

ExtensionOrigin _origin(String name) {
  return switch (name) {
    'builtin' => ExtensionOrigin.EXTENSION_ORIGIN_BUILTIN,
    'third_party' => ExtensionOrigin.EXTENSION_ORIGIN_THIRD_PARTY,
    _ => ExtensionOrigin.EXTENSION_ORIGIN_USER,
  };
}

ExtensionClass _class(String name) {
  return switch (name) {
    'browser' => ExtensionClass.EXTENSION_CLASS_BROWSER,
    'social_app' => ExtensionClass.EXTENSION_CLASS_SOCIAL_APP,
    'app' => ExtensionClass.EXTENSION_CLASS_APP,
    'site_list' => ExtensionClass.EXTENSION_CLASS_SITE_LIST,
    'free_media' => ExtensionClass.EXTENSION_CLASS_FREE_MEDIA,
    'external_companion' => ExtensionClass.EXTENSION_CLASS_EXTERNAL_COMPANION,
    _ => ExtensionClass.EXTENSION_CLASS_UNSPECIFIED,
  };
}

SelectorMatch _match(String name) {
  return switch (name) {
    'prefix' => SelectorMatch.SELECTOR_MATCH_PREFIX,
    'domain_suffix' => SelectorMatch.SELECTOR_MATCH_DOMAIN_SUFFIX,
    'exact_ignore_case' => SelectorMatch.SELECTOR_MATCH_EXACT_IGNORE_CASE,
    _ => SelectorMatch.SELECTOR_MATCH_EXACT,
  };
}

String originLabel(ExtensionOrigin origin) {
  return switch (origin) {
    ExtensionOrigin.EXTENSION_ORIGIN_BUILTIN => 'Built-in',
    ExtensionOrigin.EXTENSION_ORIGIN_THIRD_PARTY => 'Third-party',
    ExtensionOrigin.EXTENSION_ORIGIN_USER => 'Yours',
    _ => 'Yours',
  };
}

String classLabel(ExtensionClass kind) {
  return switch (kind) {
    ExtensionClass.EXTENSION_CLASS_BROWSER => 'Browser',
    ExtensionClass.EXTENSION_CLASS_SOCIAL_APP => 'Social',
    ExtensionClass.EXTENSION_CLASS_APP => 'App',
    ExtensionClass.EXTENSION_CLASS_SITE_LIST => 'Site list',
    ExtensionClass.EXTENSION_CLASS_FREE_MEDIA => 'Free media',
    ExtensionClass.EXTENSION_CLASS_EXTERNAL_COMPANION => 'External companion',
    _ => '',
  };
}

bool canRemoveExtension(String id, ExtensionOrigin origin) {
  if (id.startsWith('lockin.phone.')) return false;
  return origin == ExtensionOrigin.EXTENSION_ORIGIN_USER ||
      origin == ExtensionOrigin.EXTENSION_ORIGIN_THIRD_PARTY;
}
