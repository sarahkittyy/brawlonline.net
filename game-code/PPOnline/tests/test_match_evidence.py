"""Replay the sanitized stock pair traces stored in the Wii repository."""
import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from check_match import compare,validate_control,validate_substage,validate_heap_audit

class Evidence(unittest.TestCase):
    def setUp(self):
        self.data=json.loads((Path(__file__).resolve().parents[3]/"stock-results.json").read_text())
        self.good=self.data["unrankedAnchor"]

    def replay(self, pair):
        with tempfile.TemporaryDirectory() as temp, contextlib.redirect_stdout(io.StringIO()):
            for i, rows in enumerate(pair):
                seat=Path(temp,str(i))
                seat.mkdir()
                (seat/"network.log").write_text(chr(10).join(rows),encoding="utf8")
            compare(Path(temp))

    def test_native_return(self):
        from disc_evidence import native_return
        for mode,step in (("Direct","Direct lobby entered"),("Unranked","training state=90003 screen=4")):
            events=["launcher "+mode+" requested","screen=2 ",step,"screen=5 ",
                    "game set frame=40","postgame grid stable"]
            def accepted(items):
                return native_return("".join("[BO-Wii] "+item+"\n" for item in items),mode.lower())
            self.assertTrue(accepted(events))
            for i in range(len(events)):
                self.assertFalse(accepted(events[:i]+events[i+1:]))
            self.assertFalse(accepted(events+["screen=5 "]))
            self.assertFalse(accepted(events+["variant accepted=0"]))
            self.assertFalse(accepted(events[:-2]+events[-2:][::-1]))

    def test_native_rematch(self):
        from disc_evidence import native_return
        for mode, step in (("Direct","Direct lobby entered"),("Unranked","training state=90003 screen=4")):
            events = ["launcher "+mode+" requested", "screen=2 ", step, "screen=5 ",
                      "game set frame=40", "rematch game=2", "screen=4 ", "screen=5 ",
                      "game set frame=90", "postgame grid stable"]
            def accepted(items, count=2):
                log = "".join("[BO-Wii] "+item+"\n" for item in items)
                return native_return(log, mode.lower(), count)
            self.assertTrue(accepted(events))
            for i in range(len(events)):
                self.assertFalse(accepted(events[:i]+events[i+1:]))
            self.assertFalse(accepted(events, 1))
            self.assertFalse(accepted(events+["game set frame=90"]))
            self.assertFalse(accepted(events[:5]+["rematch game=3"]+events[6:]))
            self.assertFalse(accepted(events[:4]+[events[5],events[4]]+events[6:]))

    def test_hand_requires_network_and_draw_motion_each_round(self):
        from disc_evidence import hand_motion
        def trace(kind,flat=False):
            return "".join(f"[BO-Wii] CSS hand {kind} x={i} y={0 if flat else -i}\n"
                           for i in range(5))
        rx=trace("sample=1")
        draw=trace("drawn")
        for partial in ("",rx,draw,rx+trace("drawn",True),trace("sample=2",True)+draw):
            checks=hand_motion(rx+draw+"[BO-Wii] rematch game=2\n"+partial)
            self.assertEqual([r["moved"] for r in checks],[True,False])

    def test_heap_windows(self):
        row="full heap tick=247 bytes=671744 blocks=57 peakTicks=3881 restores=7\n"
        validate_heap_audit(row+row.replace("247","547"))
        costs="costs tick=247 capturePeak=100 restoreAll=60 totalBlocks=522\n"
        burst=row.replace("57","210")
        validate_heap_audit(costs+burst)
        words="words tick=247 staticBytes=15264 undoBytes=12196 limit=73728\n"
        validate_heap_audit(words+costs+burst,require_words=True)
        for bad in ("",words*2,words.replace("247","547"),words.replace("12196","73732"),
                    words.replace("12196","400"),words.replace("15264","0")):
            with self.assertRaises(ValueError):
                validate_heap_audit(bad+costs+burst,require_words=True)
        for bad in (costs+row,costs.replace("522","1345")+burst,
                    costs.replace("522","209")+burst,costs+burst+burst):
            with self.assertRaises(ValueError):
                validate_heap_audit(bad)
        for bad in ("",row+row,row+"full overflow",row.replace("57","193"),
                    row.replace("restores=7","restores=6"),row.replace("671744","1")):
            with self.assertRaises(ValueError):
                validate_heap_audit(bad)

    def test_mixed_capture_evidence(self):
        path=Path(__file__).resolve().parents[3]/"mixed-capture-results.json"
        rows=json.loads(path.read_text())["sessions"]
        rings=json.loads(path.with_name("ring-capture-results.json").read_text())
        for release in ("beforeReclaim","sessions"):
            extended=rings[release]
            self.assertTrue(all(r["sustained"] for r in extended))
            self.assertTrue(all(r["stress"]==(release=="sessions") for r in extended))
            self.check_sessions(extended)
            self.assertGreaterEqual(sum(len(r["games"]) for r in extended),3)
        half=json.loads(path.with_name("half-capture-results.json").read_text())
        self.assertEqual(sum(len(s["games"]) for s in half["sessions"]),3)
        for s in half["sessions"]:
            self.assertTrue(s["stress"] and s["sustained"])
            for g in s["games"]:
                self.assertEqual(g["sparsePageBytes"],512)
        self.check_sessions(half["sessions"])
        self.assertTrue(all("sustained" not in r for r in rows))
        self.check_sessions(rows)
        self.assertGreaterEqual(len(rings["additionalTrials"]),7)
        for row in rings["additionalTrials"]:
            self.assertRegex(row["rel"],r"^[0-9a-f]{64}$")
            self.assertTrue(row["comparison"])
            self.assertTrue(row["games"])
            failures=[f for g in row["games"] for f in g["rejected"]]
            if failures:
                self.assertFalse(row["capturePass"])
            for f in failures:
                self.assertEqual((f["tick"]-230)%300,f["step"])
                self.assertLessEqual(f["step"],10+row["scheduled"])
        fixtures=rings["offline"]
        self.assertEqual({tuple(r["fixture"]) for r in fixtures},
                         {("fox","samus","battlefield"),("mario","marth","final_destination")})
        for item in fixtures:
            case,=item["cases"]
            self.assertTrue(item["matched"] and case["matched"] and case["heldAttackVerified"])
            self.assertFalse(case["initial"] or case["different"])
            self.assertEqual((case["resourceGroups"],case["depth"],case["coverageChecks"]),(4,7,14))
            self.assertGreater(case["wrongTicks"],0)
            self.assertEqual(case["gamePadChecks"],30)
            self.assertEqual(len(case["powerpc"]["captureTicks"]),7-int(case["pendingCorrection"]))
            self.assertGreater(case["powerpc"]["restoreTicks"],0)
            self.assertLessEqual(case["powerpc"]["storageBytes"],736*1024)

    def check_sessions(self,rows):
        from mixed_matrix import sparse_windows
        current=[r for r in rows if r["resourceGroups"]==4]
        self.assertEqual({r["mode"] for r in current},{"Unranked","Direct Friends"})
        self.assertEqual(len({r["nativeRel"] for r in current}),1)
        self.assertEqual(len({r["desktopTestRel"] for r in rows}),1)
        for row in rows:
            self.assertTrue(row["passed"] and row["history"] and row["sessions"] and row["gameSet"])
            self.assertFalse(row["nativeFault"] or row["taskMismatch"])
            self.assertEqual(row["desktopWarningCount"],0)
            self.assertEqual(row["starts"],len(row["games"]))
            self.assertRegex(row["nativeRel"],r"^[0-9a-f]{64}$")
            self.assertRegex(row["desktopTestRel"],r"^[0-9a-f]{64}$")
            if row["mode"]=="Direct Friends":
                self.assertGreater(sum(loss for _,_,loss in row["relay"]),0)
            for game in row["games"]:
                trace=game["trace"]
                self.assertGreater(trace["fighterChecks"],0)
                for key in ("missingFrames","differences","rngDifferences"):
                    self.assertEqual(trace[key],0)
                self.assertIsNone(game["pads"]["firstMismatch"])
                ticks=game["timing"]["ticks"]
                self.assertEqual(game["pads"]["compared"],ticks)
                fmt=("[BO-Wii] sparse tick={} depth={} image={} hot={} bytes={} "
                     "peak={} scan={} build={} init={}")
                if game.get("sparsePageBytes")==512:
                    fmt=fmt.replace(" hot="," hot512=")
                log="\n".join(fmt.format(*r) for r in game["sparse"])
                self.assertEqual(sparse_windows(log,ticks,sustained=row.get("sustained",False),
                                                stress=row.get("stress",False)),game["sparse"])

    def test_file_choice(self):
        load="file stage=5 substage=1 index=1\n"
        stage="construct stage=5 variant=1 STEX=53544558 flags=0000 op=1 range=2 picked=1"
        validate_substage(load+stage,1)
        validate_substage(stage.replace("flags=0000","flags=0020"),1)
        for bad in (stage,load,stage+load,load.replace("index=1","index=0")+stage,
                    load+stage.replace("variant=1","variant=0"),
                    load+stage.replace("picked=1","picked=0"),
                    load+stage.replace("range=2","range=1"),
                    load+stage.replace("op=1","op=0"),
                    load+stage.replace("flags=0000","flags=0008")):
            with self.assertRaises(ValueError):
                validate_substage(bad,1)

    def test_fixed(self):
        self.replay(self.good)
        self.replay(self.data["directAnchorJitter"])
        self.replay(self.data["directNewAccounts"])
        self.replay(self.data["unrankedHistoryJitter"])
        self.replay(self.data["directControllerHistory"])
        self.replay(self.data["directPadPass"])
        self.replay(self.data["unrankedPadPassJitter"])
        self.replay(self.data["directControlJitter"])
        self.replay(self.data["mixedControllers"])
        self.replay(self.data["mixedEarlyJitter"])
        for name in ("directControlJitter","mixedControllers","mixedEarlyJitter"):
            for rows in self.data[name]:
                with contextlib.redirect_stdout(io.StringIO()):
                    validate_control(chr(10).join(rows))

    def test_bad_prediction_counters(self):
        log=("control tick=0 repeat=0 helped=0 hurt=0 waited=0 totalMs=0 peakMs=0\n"
             "samples tick=0 reads=0 changes=0 hints=0 misses=0 sent=0\n"
             "control tick=600 repeat=120 helped=90 hurt=1 waited=20 totalMs=150 peakMs=20\n"
             "samples tick=600 reads=620 changes=110 hints=530 misses=31 sent=540")
        with contextlib.redirect_stdout(io.StringIO()):
            validate_control(log)
        for corrupt in (log.replace("misses=31","misses=30"),log.replace("peakMs=20","peakMs=200"),
                        log.replace("sent=540","sent=0"),log.replace("control tick=600","missing")):
            with self.assertRaises(ValueError):
                validate_control(corrupt)

    def test_old_divergence(self):
        with self.assertRaisesRegex(ValueError,"3330, 0"):
            self.replay(self.data["unrankedPose"])

    def test_matching_gaps(self):
        for prefix in ("play=2400 ", "state frame=2100 ", "pose frame=3330 ", "fighter port=1 "):
            with self.subTest(prefix=prefix), self.assertRaises(ValueError):
                self.replay([[x for x in rows if not x.startswith(prefix)] for rows in self.good])

    def test_conflicting_duplicate(self):
        rows=self.good[0]
        i=next(i for i,x in enumerate(rows) if x.startswith("pose frame=3330 "))
        rows.insert(i,rows[i].replace("x=","x=1"))
        with self.assertRaisesRegex(ValueError,"conflicting samples"):
            self.replay(self.good)

    def test_missing_return(self):
        with self.assertRaisesRegex(ValueError,"return to character select"):
            self.replay([[x for x in rows if not x.startswith("screen=2 ")] for rows in self.good])

if __name__=="__main__":
    unittest.main()
