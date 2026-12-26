"""Negative controls for the staging PowerPC heap mirror audit."""
import unittest
from mixed_trace import check_journal


def sample(windows,blocks,ticks=1000):
    return f"[BO-Wii] journal windows={windows} blocks={blocks} peakTicks={ticks}\n"


class Trace(unittest.TestCase):
    def test_boundary(self):
        line=sample(30,4)
        self.assertEqual(check_journal(line,599)["blocks"],4)
        self.assertEqual(check_journal(line+sample(60,7),600)["windows"],60)

    def test_reject(self):
        line=sample(30,4)
        for log in ("",line,line*2,sample(60,7)+line,line+sample(60,3),
                    line+sample(60,5,20),sample(30,0)+sample(60,0),
                    line+sample(60,7)+"[BO-Wii] journal mismatch tick=601"):
            with self.subTest(log=log),self.assertRaises(ValueError):
                check_journal(log,600)


if __name__=="__main__":
    unittest.main()
