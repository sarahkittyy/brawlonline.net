"""Keep the earliest divergence when a later score is disputed."""
import json
from pathlib import Path
import tempfile
import unittest
from mixed_trace import audit, OutcomeMismatch


class Outcomes(unittest.TestCase):
    def test_same_winner_different_damage_is_a_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder=Path(tmp)
            (folder/"0").mkdir()
            rows=[]
            log=[]
            for f in range(120,361):
                log.append(f"state frame={f} rng=00000000,00000000,00000000")
                players=[]
                for port,stocks in enumerate((4,0)):
                    damage=0x41e00000 if port and f==360 else 0
                    action=int(port==0 and f==220)
                    players.extend([0,damage,stocks,0,0,action])
                    log.append(f"fighter port={port} stocks={stocks} gameframe={f} damage={0x41c8f5c3 if damage else 0:08x}")
                    log.append(f"pose frame={f} port={port} x=00000000 y=00000000 lr=00000000 action=0")
                rows.append([f,0,0,0,int(f==220),0,0,0,0,0,0,players])
            log.append("final frame=360 stage=33 stocks=4,0 damage=00000000,41c8f5c3")
            (folder/"0/network.log").write_text("\n".join(log))
            (folder/"frames.json").write_text(json.dumps(rows))
            with self.assertRaises(OutcomeMismatch) as dispute:
                audit(folder)
            self.assertEqual(dispute.exception.trace["firstDifference"],[(220,0)])
            self.assertEqual(dispute.exception.trace["firstRngDifference"],[221])
            # A controlled replay can explain an observation without
            # overwriting the original match's failure.
            rows[-1][11][7]=0x41c8f5c3
            rows[220-120][11][5]=0
            rows[220-120][4]=0
            replay=audit(folder,replay_rows=rows)
            self.assertEqual(replay["differences"],0)
            self.assertEqual(replay["rngDifferences"],0)
            (folder/"desktop-set").write_text("241")
            with self.assertRaises(OutcomeMismatch) as different_end:
                audit(folder,replay_rows=rows)
            self.assertEqual(different_end.exception.trace["decidingFrames"],dict(desktop=361,wii=360))
            (folder/"desktop-set").write_text("240")
            with self.assertRaises(OutcomeMismatch):
                audit(folder)


if __name__=="__main__":
    unittest.main()
