import json
from pathlib import Path
import unittest

from telemetry import compile_preset, replay

FIXTURES = Path(__file__).resolve().parents[1] / "tests" / "fixtures"


class ReplayTest(unittest.TestCase):
    def setUp(self):
        self.config = json.loads((FIXTURES / "drive.json").read_text())
        self.rows = json.loads((FIXTURES / "samples.json").read_text())

    def test_edge(self):
        preset = compile_preset(self.config, self.rows)
        self.assertEqual([e["time"] for e in preset["triggers"]], [.2, 1.3])
        self.config["bindings"]["engage"] = {"field": "speed", "at_least": 20}
        preset = compile_preset(self.config, self.rows)
        self.assertEqual([e["time"] for e in preset["triggers"]], [.6, 1.7])
        with self.assertRaises(ValueError):
            compile_preset(self.config, self.rows + self.rows)

    def test_reference(self):
        result = replay(self.config, self.rows)
        wav = Path(result["project"]) / "preview.wav"
        self.assertEqual(result["render"]["clippedSamples"], 0)
        for t in [.2, 1.3]:
            self.assertTrue(any(abs(onset-t) < .025 for onset in result["actual"]["onsets_s"]))
        again = replay(self.config, self.rows, wav)
        self.assertAlmostEqual(again["pitch_delta_cents"], 0)
        self.assertEqual(again["onset_count_delta"], 0)
        for row in self.rows:
            row["speed"] = 0
            row["mode"] = "PARK"
        parked = replay(self.config, self.rows, wav)
        self.assertLess(parked["onset_count_delta"], 0)
        self.assertLess(parked["pitch_delta_cents"], -100)


if __name__ == "__main__":
    unittest.main()
