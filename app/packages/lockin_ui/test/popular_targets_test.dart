import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  setUp(PopularTargets.reset);

  test('hosts and packages come from catalog/popular-targets.json', () {
    final hosts = PopularTargets.hosts.map((e) => e.host).toSet();
    expect(hosts, containsAll(['instagram.com', 'youtube.com', 'tiktok.com']));

    final packages = {
      for (final entry in PopularTargets.apps) entry.id: entry.package,
    };
    expect(packages['instagram'], 'com.instagram.android');
    expect(packages['tiktok'], 'com.zhiliaoapp.musically');
    expect(packages['twitter'], 'com.twitter.android');
  });

  test('iconFor reads kit icons from the same catalog', () {
    expect(
      PopularTargets.iconFor('com.instagram.android'),
      Icons.camera_alt_outlined,
    );
    expect(PopularTargets.iconFor('shorts'), Icons.bolt_rounded);
    expect(TargetIcon.iconFor('com.android.chrome'), Icons.web);
  });
}
