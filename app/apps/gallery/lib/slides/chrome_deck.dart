import '../deck_page.dart';
import 'block_slide.dart';
import 'controls_slide.dart';
import 'rows_slide.dart';

final chromeDeck = <DeckPage>[
  DeckPage('blocked', 'Blocked', (nav) => BlockSlide(nav: nav)),
  DeckPage('controls', 'Controls', (nav) => ControlsSlide(nav: nav)),
  DeckPage('rows', 'Rows', (nav) => RowsSlide(nav: nav), height: 1040),
];
