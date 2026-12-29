import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

const packConfigType = 'lockin.extension.v1.ExtensionPack';

const adultScreenExtensionId = 'lock-in.extension.vision.adult';

const _skippedKinds = {'app', 'activity', 'host', 'guarded_surface', 'tile'};

/// Rows for enabled packs whose config is an [ExtensionPack].
///
/// Kinds the app picker and the web host already use are left out.
/// An installed site list is one Block site list chip. The saved key lives on the rule.
List<PackField> packFieldsFor(PolicyBundle bundle) {
  final fields = <PackField>[];
  for (final installed in bundle.extensions) {
    if (!installed.enabled || !installed.hasManifest()) continue;
    final manifest = installed.manifest;
    if (manifest.id.startsWith('lock-in.extension.list.')) {
      final slug = manifest.id.substring('lock-in.extension.list.'.length);
      if (slug.isEmpty) continue;
      fields.add(
        PackField(
          extensionId: manifest.id,
          title: 'Block site list',
          kind: 'list',
          choices: [
            (
              key: slug,
              label: manifest.displayName.isEmpty ? slug : manifest.displayName,
            ),
          ],
        ),
      );
      continue;
    }
    if (manifest.configType != packConfigType) continue;
    final ExtensionPack pack;
    try {
      pack = installed.config.isEmpty
          ? ExtensionPack()
          : ExtensionPack.fromBuffer(installed.config);
    } catch (_) {
      continue;
    }
    for (final spec in manifest.selectors) {
      if (spec.kind.isEmpty || _skippedKinds.contains(spec.kind)) continue;
      final choices = pack.choices.isNotEmpty
          ? [
              for (final choice in pack.choices)
                (
                  key: choice.key,
                  label: choice.label.isEmpty ? choice.key : choice.label,
                ),
            ]
          : [
              for (final surface in pack.surfaces)
                (
                  key: surface.key,
                  label: surface.displayName.isEmpty
                      ? surface.key
                      : surface.displayName,
                ),
            ];
      fields.add(
        PackField(
          extensionId: manifest.id,
          title: manifest.displayName.isEmpty
              ? spec.displayName
              : manifest.displayName,
          kind: spec.kind,
          placeholder: spec.keyExample,
          choices: choices,
        ),
      );
    }
  }
  return fields;
}

/// Rule targets for surfaces declared by enabled `social_app` extensions
/// (for example Instagram Reels, Explore, Stories, and DM-only presets).
List<RuleTarget> socialAppSurfaces(PolicyBundle bundle) {
  final targets = <RuleTarget>[];
  for (final installed in bundle.extensions) {
    if (!installed.enabled || !installed.hasManifest()) continue;
    final manifest = installed.manifest;
    if (manifest.extensionClass != ExtensionClass.EXTENSION_CLASS_SOCIAL_APP) {
      continue;
    }
    if (manifest.configType != packConfigType) continue;
    final ExtensionPack pack;
    try {
      pack = installed.config.isEmpty
          ? ExtensionPack()
          : ExtensionPack.fromBuffer(installed.config);
    } catch (_) {
      continue;
    }
    final appLabel = manifest.displayName.isEmpty
        ? manifest.id
        : manifest.displayName;
    for (final surface in pack.surfaces) {
      if (surface.key.isEmpty) continue;
      final label = surface.displayName.isEmpty
          ? surface.key
          : surface.displayName;
      final detail = surface.webPathPrefixes.isNotEmpty
          ? surface.webPathPrefixes.first
          : '$appLabel in-app surface';
      targets.add(
        RuleTarget(
          name: '$appLabel: $label',
          package: surface.key,
          detail: detail,
          kind: 'surface',
          extensionId: manifest.id,
          icon: Icons.layers_outlined,
        ),
      );
    }
  }
  return targets;
}

/// Rich multi-surface and entity options for enabled `social_app` extensions.
List<SocialAppPackOption> socialAppPacksFor(PolicyBundle bundle) {
  final packs = <SocialAppPackOption>[];
  for (final installed in bundle.extensions) {
    if (!installed.enabled || !installed.hasManifest()) continue;
    final manifest = installed.manifest;
    if (manifest.extensionClass != ExtensionClass.EXTENSION_CLASS_SOCIAL_APP) {
      continue;
    }
    if (manifest.configType != packConfigType) continue;
    final ExtensionPack pack;
    try {
      pack = installed.config.isEmpty
          ? ExtensionPack()
          : ExtensionPack.fromBuffer(installed.config);
    } catch (_) {
      continue;
    }
    final surfaces = <SocialAppSurfaceChoice>[];
    for (final surface in pack.surfaces) {
      if (surface.key.isEmpty) continue;
      final label = surface.displayName.isEmpty
          ? surface.key
          : surface.displayName;
      final isElement =
          surface.hideViewIds.isNotEmpty &&
          surface.matchViewIds.isEmpty &&
          surface.matchText.isEmpty &&
          surface.webPathPrefixes.isEmpty;
      final group = surface.group.isNotEmpty
          ? surface.group
          : _surfaceGroup(surface.key, isElement: isElement);
      surfaces.add(
        SocialAppSurfaceChoice(
          key: surface.key,
          label: label,
          group: group,
          supportsHide:
              surface.hideViewIds.isNotEmpty ||
              surface.webHideSelectors.isNotEmpty,
          supportsRedirect:
              surface.redirectViewIds.isNotEmpty ||
              surface.redirectBack ||
              surface.navEdges.isNotEmpty ||
              surface.deepLinkUris.isNotEmpty,
        ),
      );
    }
    final elements = <SocialAppSurfaceChoice>[
      for (final elem in pack.elements)
        if (elem.key.isNotEmpty)
          SocialAppSurfaceChoice(
            key: elem.key,
            label: elem.displayName.isEmpty ? elem.key : elem.displayName,
            group: elem.group.isEmpty ? 'UI Elements to Hide' : elem.group,
            supportsHide: true,
            nudgeScroll: elem.nudgeScroll,
          ),
    ];
    final controls = <SocialAppChoice>[
      for (final ctrl in pack.webControls)
        if (ctrl.key.isNotEmpty)
          SocialAppChoice(
            key: ctrl.key,
            label: ctrl.displayName.isEmpty ? ctrl.key : ctrl.displayName,
          ),
    ];
    final entityKinds = <SocialAppChoice>[
      for (final spec in manifest.selectors)
        if (spec.kind.isNotEmpty &&
            spec.kind != 'surface' &&
            spec.kind != 'element' &&
            spec.kind != 'control' &&
            !spec.kind.startsWith('notif_'))
          SocialAppChoice(
            key: spec.kind,
            label: spec.displayName.isEmpty ? spec.kind : spec.displayName,
          ),
    ];
    final notifCats = <SocialAppChoice>[
      for (final pattern in pack.notificationPatterns)
        if (pattern.categoryKey.isNotEmpty)
          SocialAppChoice(
            key: pattern.categoryKey,
            label: pattern.displayName.isEmpty
                ? pattern.categoryKey
                : pattern.displayName,
          ),
    ];
    final redirectChoices = <SocialAppChoice>[
      for (final surface in pack.surfaces)
        if (surface.allowAsRedirectTarget ||
            surface.key == pack.defaultRedirectSurface ||
            surface.deepLinkUris.isNotEmpty ||
            surface.redirectViewIds.isNotEmpty ||
            surface.key == 'direct' ||
            surface.key == 'direct_inbox')
          SocialAppChoice(
            key: surface.key,
            label: surface.displayName.isEmpty
                ? surface.key
                : surface.displayName,
          ),
    ];
    packs.add(
      SocialAppPackOption(
        extensionId: manifest.id,
        displayName: manifest.displayName.isEmpty
            ? manifest.id
            : manifest.displayName,
        appIds: [
          for (final id in pack.packageIds)
            if (id.isNotEmpty) id,
        ],
        webHosts: [
          for (final h in pack.webHosts)
            if (h.isNotEmpty) h,
        ],
        surfaces: surfaces,
        elements: elements,
        controls: controls,
        entityKinds: entityKinds,
        notificationCategories: notifCats,
        supportsHide: manifest.actuators.contains(
          ActuatorKind.ACTUATOR_KIND_HIDE_SURFACE,
        ),
        supportsRedirect: manifest.actuators.contains(
          ActuatorKind.ACTUATOR_KIND_REDIRECT,
        ),
        redirectChoices: redirectChoices.isNotEmpty
            ? redirectChoices
            : (manifest.id == 'lock-in.extension.social.instagram'
                  ? const [
                      SocialAppChoice(key: 'direct', label: 'Direct Messages'),
                    ]
                  : const []),
        defaultRedirectSurface: pack.defaultRedirectSurface,
      ),
    );
  }
  return packs;
}

String _surfaceGroup(String key, {required bool isElement}) {
  if (isElement) return 'UI Elements to Hide';
  if (key == 'home_feed' ||
      key == 'explore' ||
      key == 'search' ||
      key == 'create' ||
      key == 'comments' ||
      key == 'in_app_browser' ||
      key == 'non_dm') {
    return 'Feed & Discovery';
  }
  if (key.startsWith('reels') || key.startsWith('stories')) {
    return 'Stories & Reels';
  }
  if (key.contains('profile')) return 'Profiles';
  if (key.startsWith('direct')) return 'Direct Messages';
  if (key == 'notifications' || key == 'follow_requests') {
    return 'Notifications & Follow Requests';
  }
  return 'Surfaces';
}

/// Kinds (`app`, `host`, `surface`, or entity selectors) an enabled extension can hide.
///
/// The apps builtin does not qualify. A selector kind has to match the target.
Set<String> hideSurfaceKinds(PolicyBundle bundle) {
  final kinds = <String>{};
  for (final installed in bundle.extensions) {
    if (!installed.enabled || !installed.hasManifest()) continue;
    final manifest = installed.manifest;
    final hides = manifest.actuators.contains(
      ActuatorKind.ACTUATOR_KIND_HIDE_SURFACE,
    );
    if (!hides) continue;
    for (final spec in manifest.selectors) {
      if (spec.kind.isNotEmpty &&
          !spec.kind.startsWith('notif_') &&
          spec.kind != 'guarded_surface' &&
          spec.kind != 'tile') {
        kinds.add(spec.kind);
      }
    }
  }
  return kinds;
}

/// Installed Freepik variant, treating the legacy `int8` value as `fp16`.
String? adultScreenVariant(PolicyBundle bundle) {
  for (final installed in bundle.extensions) {
    if (!installed.enabled || !installed.hasManifest()) continue;
    if (installed.manifest.id != adultScreenExtensionId) continue;
    if (installed.config.isEmpty) return null;
    final AdultScreenInstall config;
    try {
      config = AdultScreenInstall.fromBuffer(installed.config);
    } catch (_) {
      return null;
    }
    return AdultScreenWeights.fromWire(config.variant)?.name;
  }
  return null;
}
