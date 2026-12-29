/// Shared constants for rules and flows.
library;

/// Flow id for the rule editor. A later save replaces this flow. An empty target list removes it.
const editorFlowId = 'editor';

/// Flow id for apps chosen on the pick-target screen.
const pickedAppsFlowId = 'picked-apps';

/// Flow id for the YouTube parts chosen on the pick-target screen.
const pickedPartsFlowId = 'picked-parts';

const appsExtensionId = 'lockin.builtin.apps';
const webExtensionId = 'lockin.builtin.web';
const detectExtensionId = 'lockin.builtin.detect';

/// 9:00 pm, the start the editor shows for a time window.
const nightStartMinute = 21 * 60;

/// 7:00 am, the end the editor shows for a time window.
const nightEndMinute = 7 * 60;

/// The daily limit the editor shows.
const dailyLimitMinutes = 20;

/// The pause the editor shows before the chosen action.
const pauseSeconds = 15;

/// The app the redirect action says it opens.
const redirectLabel = 'Kindle';
