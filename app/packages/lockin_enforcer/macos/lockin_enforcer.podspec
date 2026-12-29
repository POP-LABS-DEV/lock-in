#
# To learn more about a Podspec see http://guides.cocoapods.org/syntax/podspec.html.
# Run `pod lib lint lockin_enforcer.podspec` to validate before publishing.
#
Pod::Spec.new do |s|
  s.name             = 'lockin_enforcer'
  s.version          = '0.0.1'
  s.summary          = 'Lock-In macOS enforcer plugin.'
  s.description      = 'Registers the Dart plugin. Enforcement talks to lockind-macos over the local socket.'
  s.homepage         = 'https://github.com/POP-LABS-DEV/lock-in'
  s.license          = { :type => 'AGPL-3.0-only' }
  s.author           = { 'Lock-In' => 'lockin@lockin.dev' }

  s.source           = { :path => '.' }
  s.source_files = 'lockin_enforcer/Sources/lockin_enforcer/**/*'

  # If your plugin requires a privacy manifest, for example if it collects user
  # data, update the PrivacyInfo.xcprivacy file to describe your plugin's
  # privacy impact, and then uncomment this line. For more information,
  # see https://developer.apple.com/documentation/bundleresources/privacy_manifest_files
  # s.resource_bundles = {'lockin_enforcer_privacy' => ['lockin_enforcer/Sources/lockin_enforcer/PrivacyInfo.xcprivacy']}

  s.dependency 'FlutterMacOS'

  s.platform = :osx, '10.11'
  s.pod_target_xcconfig = { 'DEFINES_MODULE' => 'YES' }
  s.swift_version = '5.0'
end
