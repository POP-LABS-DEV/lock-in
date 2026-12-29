import 'deck_page.dart';
import 'slides/buddy_deck.dart';
import 'slides/chrome_deck.dart';
import 'slides/device_deck.dart';
import 'slides/health_deck.dart';
import 'slides/legal_deck.dart';
import 'slides/link_deck.dart';
import 'slides/moment_deck.dart';
import 'slides/network_deck.dart';
import 'slides/rules_deck.dart';
import 'slides/settings_deck.dart';
import 'slides/updates_deck.dart';

export 'deck_page.dart';

final deckPages = <DeckPage>[
  ...deviceDeck,
  ...rulesDeck,
  ...buddyDeck,
  ...settingsDeck,
  ...updatesDeck,
  ...legalDeck,
  ...healthDeck,
  ...linkDeck,
  ...networkDeck,
  ...chromeDeck,
  ...momentDeck,
];
