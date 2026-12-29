import io
import unittest
from unittest.mock import patch

import binder_probe


def dump(pid=123, local=25):
    return f"""** MEMINFO in pid {pid} [dev.lockin.v2] **
       Local Binders: {local}   Proxy Binders: 40
    Death Recipients: 12    WebViews: 0"""


class BinderProbeTest(unittest.TestCase):
    def test_missing_counts_are_not_zero(self):
        with self.assertRaises(ValueError):
            binder_probe.parse_meminfo(dump().split("Death")[0])

    @patch("subprocess.check_output")
    def test_non_emulator_never_reaches_meminfo(self, shell):
        with self.assertRaises(ValueError):
            binder_probe.probe("device", "capture", 9, 1, 3)
        shell.assert_not_called()
        shell.return_value = "0"
        with self.assertRaises(ValueError):
            binder_probe.probe("emulator-5554", "capture", 9, 1, 3)
        self.assertEqual(shell.call_count, 1)

    @patch("sys.stdout", new_callable=io.StringIO)
    @patch("time.sleep", return_value=None)
    @patch("subprocess.check_output")
    def test_plateau_spike_growth_and_restart(self, shell, _sleep, _output):
        for counts, expected in (([25] * 11 + [900], 0), (range(12), 1)):
            shell.side_effect = ["1", *(dump(local=count) for count in counts)]
            self.assertEqual(binder_probe.probe("emulator-5554", "dns", 9, 1, 3), expected)
        shell.side_effect = ["1", dump(), dump(pid=456)]
        with self.assertRaisesRegex(ValueError, "restarted"):
            binder_probe.probe("emulator-5554", "reconnect", 9, 1, 3)
