import unittest, json, os, sys
sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
import splc

ROOT = os.path.join(os.path.dirname(__file__), "..", "..", "sovereign.spl")
SCHEMA = open(ROOT, encoding="utf-8").read()

class TestParser(unittest.TestCase):
    def test_parse_root(self):
        sch = splc.parse(SCHEMA)
        self.assertEqual(set(sch.messages),
            {"W4RomanDecree", "SettlementReceipt", "SettlementProposal", "SignedListing"})
        self.assertIn("AssetClass", sch.enums)

    def test_float_rejected(self):
        bad = SCHEMA.replace("uint64     expires_at_unix", "float64  expires_at_unix", 1)
        with self.assertRaises(ValueError):
            splc.parse(bad)

    def test_unguarded_enum_rejected(self):
        bad = SCHEMA.replace("guarded AssetClass asset", "AssetClass asset", 1)
        with self.assertRaises(ValueError):
            splc.parse(bad)

    def test_unguarded_message_rejected(self):
        with self.assertRaises(ValueError):
            splc.parse(SCHEMA + "\nmessage Empty v1 {\n    sealed string x \n}")

class TestCanon(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "gen"))
        import canon
        cls.canon = canon

    def test_deterministic(self):
        obj = {"decree_id": "0x" + "ab"*16, "max_price_units": 80000,
               "token_address": "0x" + "cd"*20, "asset": "TRAFFIC_DATA",
               "expires_at_unix": 4102444800}
        self.assertEqual(self.canon.canonicalize("W4RomanDecree", obj),
                         self.canon.canonicalize("W4RomanDecree", json.loads(json.dumps(obj))))

    def test_guarded_missing_rejected(self):
        with self.assertRaises((ValueError, KeyError)):
            self.canon.canonicalize("W4RomanDecree",
                {"decree_id": "0x" + "ab"*16, "max_price_units": 5,
                 "expires_at_unix": 1})

    def test_bad_bytes_rejected(self):
        with self.assertRaises((ValueError, KeyError)):
            self.canon.canonicalize("W4RomanDecree",
                {"decree_id": "0xabc", "max_price_units": 5,
                 "token_address": "0x" + "cd"*20, "asset": "TRAFFIC_DATA",
                 "expires_at_unix": 1})

if __name__ == "__main__":
    unittest.main()
