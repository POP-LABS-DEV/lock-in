Pod::Spec.new do |s|
  s.name             = 'lockin_enforcer'
  s.version          = '0.1.0'
  s.summary          = 'Lock-In iOS enforcer plugin.'
  s.description      = 'Pigeon bridge to Screen Time, the packet tunnel, Safari, and lockin-ffi.'
  s.homepage         = 'https://lockin.poplabs.dev'
  s.license          = { :type => 'AGPL-3.0-only' }
  s.author           = { 'Lock-In' => 'lockin@lockin.dev' }
  s.source           = { :path => '.' }
  s.source_files     = 'Classes/**/*.{swift,h,m}'
  s.public_header_files = 'Classes/**/*.h'
  s.dependency 'Flutter'
  s.platform         = :ios, '16.0'
  s.swift_version    = '5.0'
  s.static_framework = true
  s.vendored_frameworks = 'Frameworks/lockin_ffi.xcframework'
  s.frameworks       = 'FamilyControls', 'ManagedSettings', 'DeviceActivity', 'NetworkExtension', 'SafariServices', 'CoreLocation', 'CoreBluetooth', 'EventKit', 'PhotosUI', 'UserNotifications', 'BackgroundTasks', 'CoreTelephony'
  s.pod_target_xcconfig = {
    'DEFINES_MODULE' => 'YES',
    'OTHER_LDFLAGS' => '-llockin_ffi -lc++ -framework Security -framework SystemConfiguration',
    'LIBRARY_SEARCH_PATHS[sdk=iphonesimulator*]' => '"${PODS_TARGET_SRCROOT}/Frameworks/lockin_ffi.xcframework/ios-arm64-simulator"',
    'LIBRARY_SEARCH_PATHS[sdk=iphoneos*]' => '"${PODS_TARGET_SRCROOT}/Frameworks/lockin_ffi.xcframework/ios-arm64"',
  }
  s.user_target_xcconfig = {
    'OTHER_LDFLAGS' => '-llockin_ffi -lc++',
    'LIBRARY_SEARCH_PATHS[sdk=iphonesimulator*]' => '"${PODS_ROOT}/../.symlinks/plugins/lockin_enforcer/ios/Frameworks/lockin_ffi.xcframework/ios-arm64-simulator"',
    'LIBRARY_SEARCH_PATHS[sdk=iphoneos*]' => '"${PODS_ROOT}/../.symlinks/plugins/lockin_enforcer/ios/Frameworks/lockin_ffi.xcframework/ios-arm64"',
  }
end
