import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('maps system rules, blocklists, app lists, and categories to distinct icons', () {
    expect(
      targetIconFor(kind: 'screen_watch', title: 'Screen Check'),
      Icons.visibility_off_rounded,
    );
    expect(
      targetIconFor(kind: 'browser_extension', title: 'Browser extension'),
      Icons.extension_rounded,
    );
    expect(
      targetIconFor(kind: 'keywords', title: 'Keywords'),
      Icons.find_in_page_rounded,
    );
    expect(
      targetIconFor(kind: 'list', id: 'porn', title: 'Adult'),
      Icons.no_adult_content_rounded,
    );
    expect(
      targetToneFor(kind: 'list', id: 'porn', title: 'Adult'),
      LockinTone.danger,
    );
    expect(
      targetIconFor(kind: 'list', id: 'gambling', title: 'Gambling'),
      Icons.casino_rounded,
    );
    expect(
      targetIconFor(kind: 'app_list', id: 'browsers', title: 'Browsers'),
      Icons.public_rounded,
    );
    expect(
      targetIconFor(kind: 'app_list', id: 'social', title: 'Social Media'),
      Icons.groups_rounded,
    );
    expect(
      targetIconFor(
        kind: 'app_list',
        id: 'shortform-video',
        title: 'Shortform & Video',
      ),
      Icons.smart_display_rounded,
    );
    expect(
      targetIconFor(kind: 'app_list', id: 'games', title: 'Games'),
      Icons.sports_esports_rounded,
    );
    expect(
      targetIconFor(kind: 'category', id: 'adult', title: 'Adult'),
      Icons.no_adult_content_rounded,
    );
  });

  test('suspected NSFW websites resolve to 18+ deny icon and danger tone', () {
    expect(isSuspectedNsfwHostLocal('pornhub.com'), isTrue);
    expect(isSuspectedNsfwHostLocal('site.xxx'), isTrue);
    expect(isSuspectedNsfwHostLocal('rule34.paheal.net'), isTrue);
    expect(isSuspectedNsfwHostLocal('essex.ac.uk'), isFalse);
    expect(isSuspectedNsfwHostLocal('chess.com'), isFalse);

    expect(
      targetIconFor(kind: 'host', id: 'example.xxx'),
      Icons.no_adult_content_rounded,
    );
    expect(targetToneFor(kind: 'host', id: 'example.xxx'), LockinTone.danger);
    expect(
      targetIconFor(kind: 'host', id: 'hidden.example', suspectedNsfw: true),
      Icons.no_adult_content_rounded,
    );
    expect(
      targetToneFor(kind: 'host', id: 'hidden.example', suspectedNsfw: true),
      LockinTone.danger,
    );
    expect(
      targetIconFor(kind: 'host', id: 'chess.com'),
      Icons.language_rounded,
    );
  });

  test(
    'looksLikeWebsiteHost distinguishes domains from reverse-DNS app IDs',
    () {
      expect(looksLikeWebsiteHost('instagram.com'), isTrue);
      expect(looksLikeWebsiteHost('news.ycombinator.com'), isTrue);
      expect(looksLikeWebsiteHost('reddit.com/r/rust'), isTrue);
      expect(looksLikeWebsiteHost('com.instagram.android'), isFalse);
      expect(looksLikeWebsiteHost('com.discord'), isFalse);
      expect(looksLikeWebsiteHost('org.telegram.messenger'), isFalse);
      expect(looksLikeWebsiteHost('127.0.0.1'), isFalse);
      expect(looksLikeWebsiteHost('*.casino'), isFalse);
    },
  );
}
