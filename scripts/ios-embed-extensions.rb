#!/usr/bin/env ruby
# frozen_string_literal: true

# Adds Packet Tunnel, Safari, content blocker, DeviceActivity, and Shield
# extension targets to the Flutter Runner project and embeds them in the app.
# Safe to re-run: existing targets are left in place.

require 'xcodeproj'
require 'pathname'

ROOT = Pathname.new(__dir__).parent
IOS = ROOT + 'app/apps/lockin/ios'
PROJECT_PATH = IOS + 'Runner.xcodeproj'
PLUGIN = ROOT + 'app/packages/lockin_enforcer/ios'
raw_bundle_prefix = ENV['LOCKIN_BUNDLE_ID'] || ENV['APP_ID']
BUNDLE_ID_PREFIX = if raw_bundle_prefix && !raw_bundle_prefix.strip.empty?
                     raw_bundle_prefix.strip
                   else
                     'chrisalexanderpop.lockin.app'
                   end

project = Xcodeproj::Project.open(PROJECT_PATH.to_s)
runner = project.targets.find { |t| t.name == 'Runner' }
abort 'Runner target missing' unless runner

def ensure_group(project, name)
  project.main_group[name] || project.main_group.new_group(name, name)
end

def file_ref(group, path)
  existing = group.files.find { |f| f.path == path || f.name == path }
  existing || group.new_file(path)
end

def add_sources(target, group, names)
  names.each do |name|
    ref = file_ref(group, name)
    target.add_file_references([ref]) unless target.source_build_phase.files_references.include?(ref)
  end
end

def add_resources(target, group, names)
  names.each do |name|
    ref = file_ref(group, name)
    unless target.resources_build_phase.files_references.include?(ref)
      target.resources_build_phase.add_file_reference(ref)
    end
  end
end

def configure_extension(target, bundle_id:, info:, entitlements:, extra: {})
  target.build_configurations.each do |config|
    config.build_settings['PRODUCT_BUNDLE_IDENTIFIER'] = bundle_id
    config.build_settings['PRODUCT_NAME'] = '$(TARGET_NAME)'
    config.build_settings['INFOPLIST_FILE'] = info
    config.build_settings['CODE_SIGN_ENTITLEMENTS'] = entitlements
    config.build_settings['IPHONEOS_DEPLOYMENT_TARGET'] = '16.0'
    config.build_settings['TARGETED_DEVICE_FAMILY'] = '1,2'
    config.build_settings['SKIP_INSTALL'] = 'YES'
    config.build_settings['APPLICATION_EXTENSION_API_ONLY'] = 'YES'
    config.build_settings['LD_RUNPATH_SEARCH_PATHS'] = [
      '$(inherited)',
      '@executable_path/Frameworks',
      '@executable_path/../../Frameworks'
    ]
    config.build_settings['SWIFT_VERSION'] = '5.0'
    config.build_settings['GENERATE_INFOPLIST_FILE'] = 'NO'
    config.build_settings['CURRENT_PROJECT_VERSION'] = '1'
    config.build_settings['MARKETING_VERSION'] = '1.0'
    config.build_settings['ARCHS'] = 'arm64'
    config.build_settings['EXCLUDED_ARCHS[sdk=iphonesimulator*]'] = 'i386 x86_64'
    extra.each { |k, v| config.build_settings[k] = v }
  end
end

def embed_extension(project, runner, target)
  unless runner.dependencies.any? { |d| d.target == target }
    runner.add_dependency(target)
  end
  phase = runner.copy_files_build_phases.find { |p| p.name == 'Embed App Extensions' }
  unless phase
    phase = runner.new_copy_files_build_phase('Embed App Extensions')
    phase.dst_subfolder_spec = '13'
    phase.dst_path = ''
  end
  # Thin Binary must run after extensions are copied into Runner.app/PlugIns.
  thin = runner.shell_script_build_phases.find { |p| p.name == 'Thin Binary' }
  if thin
    runner.build_phases.delete(phase)
    thin_index = runner.build_phases.index(thin) || runner.build_phases.length
    runner.build_phases.insert(thin_index, phase)
  end
  product = target.product_reference
  unless phase.files_references.include?(product)
    build_file = phase.add_file_reference(product)
    build_file.settings = { 'ATTRIBUTES' => ['RemoveHeadersOnCopy'] }
  end
end

EXTENSIONS = [
  {
    name: 'PacketTunnel',
    bundle: "#{BUNDLE_ID_PREFIX}.PacketTunnel",
    info: 'PacketTunnel/Info.plist',
    entitlements: 'PacketTunnel/PacketTunnel.entitlements',
    sources: [
      'PacketTunnelProvider.swift',
      'DirectForwardIos.swift',
      'DnsForwardIos.swift',
      'UpstreamCarrierIos.swift',
      'PacketMetaIos.swift'
    ],
    extra_sources: [
      PLUGIN + 'Classes/lockin_ffi.swift',
      PLUGIN + 'Classes/UniFfi.swift',
      PLUGIN + 'Classes/PolicyFiles.swift',
      PLUGIN + 'Classes/ProtoWire.swift',
      PLUGIN + 'Classes/ProtoWalk.swift',
      PLUGIN + 'Classes/DeviceSigningKeyIos.swift',
      PLUGIN + 'Classes/TunnelStoreIos.swift',
      PLUGIN + 'Classes/TunnelFilesIos.swift',
      PLUGIN + 'Classes/NetworkSessionIos.swift',
      PLUGIN + 'Classes/UsageStoreIos.swift'
    ],
    extra: {
      'SWIFT_OBJC_BRIDGING_HEADER' => 'PacketTunnel/PacketTunnel-Bridging-Header.h',
      'SWIFT_INCLUDE_PATHS' => [
        '$(SRCROOT)/../../../packages/lockin_enforcer/ios/Headers',
        '$(SRCROOT)/../../../packages/lockin_enforcer/ios/Classes'
      ],
      'HEADER_SEARCH_PATHS' => [
        '$(inherited)',
        '$(SRCROOT)/../../../packages/lockin_enforcer/ios/Headers',
        '$(SRCROOT)/../../../packages/lockin_enforcer/ios/Classes'
      ],
      'LIBRARY_SEARCH_PATHS' => ['$(inherited)'],
      'LIBRARY_SEARCH_PATHS[sdk=iphonesimulator*]' => [
        '$(inherited)',
        '$(SRCROOT)/../../../packages/lockin_enforcer/ios/Frameworks/lockin_ffi.xcframework/ios-arm64-simulator'
      ],
      'LIBRARY_SEARCH_PATHS[sdk=iphoneos*]' => [
        '$(inherited)',
        '$(SRCROOT)/../../../packages/lockin_enforcer/ios/Frameworks/lockin_ffi.xcframework/ios-arm64'
      ],
      'OTHER_LDFLAGS' => ['$(inherited)', '-llockin_ffi', '-lc++', '-framework', 'Security',
                          '-framework', 'SystemConfiguration', '-framework', 'NetworkExtension']
    }
  },
  {
    name: 'SafariExtension',
    bundle: "#{BUNDLE_ID_PREFIX}.SafariExtension",
    info: 'SafariExtension/Info.plist',
    entitlements: 'SafariExtension/SafariExtension.entitlements',
    sources: ['SafariWebExtensionHandler.swift'],
    shared: ['ProtoWalk.swift'],
    resources: ['Resources/manifest.json', 'Resources/background.js', 'Resources/content.js']
  },
  {
    name: 'ContentBlocker',
    bundle: "#{BUNDLE_ID_PREFIX}.ContentBlocker",
    info: 'ContentBlocker/Info.plist',
    entitlements: 'ContentBlocker/ContentBlocker.entitlements',
    sources: ['ContentBlockerRequestHandler.swift'],
    resources: ['blockerList.json']
  },
  {
    name: 'DeviceActivityMonitor',
    bundle: "#{BUNDLE_ID_PREFIX}.DeviceActivityMonitor",
    info: 'DeviceActivityMonitor/Info.plist',
    entitlements: 'DeviceActivityMonitor/DeviceActivityMonitor.entitlements',
    sources: ['DeviceActivityMonitorExtension.swift'],
    extra_sources: [
      PLUGIN + 'Classes/PolicyFiles.swift',
      PLUGIN + 'Classes/ProtoWire.swift',
      PLUGIN + 'Classes/UsageStoreIos.swift'
    ]
  },
  {
    name: 'ShieldAction',
    bundle: "#{BUNDLE_ID_PREFIX}.ShieldAction",
    info: 'ShieldAction/Info.plist',
    entitlements: 'ShieldAction/ShieldAction.entitlements',
    sources: ['ShieldActionExtension.swift']
  },
  {
    name: 'ShieldConfiguration',
    bundle: "#{BUNDLE_ID_PREFIX}.ShieldConfiguration",
    info: 'ShieldConfiguration/Info.plist',
    entitlements: 'ShieldConfiguration/ShieldConfiguration.entitlements',
    sources: ['ShieldConfigurationExtension.swift']
  }
].freeze

shared_group = ensure_group(project, 'Shared')
file_ref(shared_group, 'ProtoWalk.swift')

EXTENSIONS.each do |spec|
  target = project.targets.find { |t| t.name == spec[:name] }
  target ||= project.new_target(:app_extension, spec[:name], :ios, '16.0')
  group = ensure_group(project, spec[:name])
  add_sources(target, group, spec[:sources])
  (spec[:shared] || []).each do |name|
    ref = file_ref(shared_group, name)
    target.add_file_references([ref]) unless target.source_build_phase.files_references.include?(ref)
  end
  (spec[:extra_sources] || []).each do |path|
    rel = path.relative_path_from(IOS).to_s
    ref = project.files.find { |f| f.path == rel } || project.main_group.new_file(rel)
    target.add_file_references([ref]) unless target.source_build_phase.files_references.include?(ref)
  end
  if spec[:resources]
    resource_group = group
    spec[:resources].each do |name|
      # Keep nested Safari resources under the SafariExtension group.
      ref = file_ref(resource_group, name)
      unless target.resources_build_phase.files_references.include?(ref)
        target.resources_build_phase.add_file_reference(ref)
      end
    end
  end
  configure_extension(
    target,
    bundle_id: spec[:bundle],
    info: spec[:info],
    entitlements: spec[:entitlements],
    extra: spec[:extra] || {}
  )
  embed_extension(project, runner, target)
end

project.save
puts "ios-embed-extensions: #{EXTENSIONS.map { |s| s[:name] }.join(', ')}"
