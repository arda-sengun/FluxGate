"""python scripts/test_lisanslar.py"""
import unittest

import lisanslar


class Ifade(unittest.TestCase):
    def test_secenekten_tercih_edileni_alir(self):
        for ifade, beklenen in (("Apache-2.0 OR MIT", ["MIT"]), ("Unlicense/MIT", ["MIT"]),
                                ("(MIT OR Apache-2.0) AND Unicode-3.0", ["MIT", "Unicode-3.0"]),
                                ("GPL-2.0-only OR MIT", ["MIT"])):
            self.assertEqual(lisanslar.sec(ifade), beklenen, ifade)

    def test_izinli_olmayani_reddeder(self):
        for ifade in ("GPL-2.0-only", "MIT AND LicenseRef-Ozel", "(SSPL-1.0 OR BUSL-1.1) AND MIT"):
            self.assertIsNone(lisanslar.sec(ifade), ifade)


if __name__ == "__main__":
    unittest.main()
