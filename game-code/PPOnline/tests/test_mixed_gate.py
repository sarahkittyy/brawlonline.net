"""A successful subprocess alone cannot certify a mixed run."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import mixed_matrix as matrix


class MixedGate(unittest.TestCase):
    def test_timeout_after_first_win_is_incomplete(self):
        win="Desktop end connected 1383 game set 1472 1598\n"
        lost="Desktop end ended 182 peer timed out -1 414\n"
        final="[BO-Wii] final frame=1472\n"
        self.assertTrue(matrix.complete_set(win*2,final*2,2))
        self.assertFalse(matrix.complete_set(win+lost,final*2,2))
        self.assertFalse(matrix.complete_set(win*2,final,2))
        self.assertFalse(matrix.complete_set(win,final,2))
        self.assertFalse(matrix.complete_set("","",0))

    def test_each_game_needs_its_own_live_correction(self):
        from disc_evidence import corrections
        good=dict(liveCorrections=dict(replayed=2,predicted=10,peakTicks=20,port=0))
        row=dict(predictionRequested=True,games=[good,good])
        self.assertTrue(corrections(row))
        for bad in ({},dict(good,trialError="missing"),dict(good,captureError="invalid"),
                    dict(liveCorrections=dict(good["liveCorrections"],replayed=0))):
            self.assertFalse(corrections(dict(row,games=[good,bad],**good)))
        self.assertFalse(corrections(dict(row,games=[])))

    def test_disc_requires_actual_samples(self):
        from disc_evidence import samples,corrections
        game=dict(trace=dict(fighterChecks=740,missingFrames=0,differences=0,rngDifferences=0),
                  pads=dict(compared=370,firstMismatch=None),
                  timing=dict(early=1,earlyTaken=300,earlyQueued=301))
        self.assertTrue(samples(game,True))
        for section,key in (("trace","differences"),("pads","firstMismatch"),("timing","earlyTaken")):
            self.assertFalse(samples({**game,section:{**game[section],key:0 if section=="timing" else 1}},True))
        self.assertFalse(corrections(dict(predictionRequested=True)))
        self.assertFalse(corrections(dict(liveCorrections=dict(replayed=0,predicted=10,peakTicks=20,port=0))))
        self.assertTrue(corrections(dict(liveCorrections=dict(replayed=2,predicted=10,peakTicks=20,port=0))))

    def test_late_correction(self):
        log=("[BO-Wii] speculative tick=244 received=244 port=1\n"
             "[BO-Wii] resolved tick=244 replay=1 ticks=2387\n"
             "[BO-Wii] confirmed frame=244 hash=abcd1234\n")
        self.assertEqual(matrix.live_corrections(log)["peakTicks"],2387)
        again=log.replace("244","544")
        self.assertEqual(matrix.live_corrections(log+again)["replayed"],2)
        for bad in (log.replace("244","304"),log+log,log.replace("received=244","received=245"),
                    log.replace("replay=1","replay=0"),log.split("confirmed")[0],
                    log.replace("frame=244","frame=243"),log+"[BO-Wii] trial bad"):
            with self.assertRaises(ValueError):
                matrix.live_corrections(bad)

    def test_endpoint_counts(self):
        rows=[[244,4],[246,6],[544,4]]
        log="".join(f"[BO-Wii] capture count={n} elapsed={d} tick={t}\n"
                    for (t,d),n in zip(rows,[3,3,0]))
        self.assertEqual(matrix.endpoint_counts(log,rows),dict(scans=3,skipped=7))
        for bad in ("",log+log,log.replace("count=3","count=5"),log.replace("246","248")):
            with self.assertRaises(ValueError):
                matrix.endpoint_counts(bad,rows)

    def test_disc_baseline(self):
        from disc_evidence import boot_matches
        warning="Warning: Unable to resolve read address 14000000 PC 80cb6c10\n"
        stock=warning*2+"[Syringe] Loading Plugins\n"
        game=warning*2+"[PPOnline] linked\n"
        self.assertTrue(boot_matches(stock,game))
        for a,b in ((stock,game+warning),(stock,game.replace("1400","1234")),
                    (stock+warning,game),(stock+"[PPOnline]",game),
                    (stock,game+"Invalid read"),(stock,"")):
            self.assertFalse(boot_matches(a,b))

    def test_missing_network_log(self):
        with tempfile.TemporaryDirectory() as d:
            for code in (0,1):
                raw=f"Evidence {d}\nTcl_AsyncDelete: async handler deleted by the wrong thread"
                row=matrix.summarize(code, raw)
                self.assertEqual(row["runnerError"],"Tk thread cleanup")
                self.assertFalse(row["passed"])
                self.assertFalse(row["games"])
                self.assertIsNone(row["nativeFault"])

    def test_resource_groups(self):
        from offline_replay import resource_scan
        heaps=(18,19,22,23,26,31)
        ranges=[(0x90000000+i*16384,8224) for i in heaps]
        class Sim:
            tick=0
            def frame_advance(self,n):
                self.tick+=n
            def read_u32(self,a):
                i,field=divmod(a-0x80494958,16)
                return ranges[heaps.index(i)][field//4-1]
            def snapshot(self):
                image=bytearray(6*8224)
                # Each lane changes for just its second sample.
                if self.tick in (2,3,6,7):
                    i=self.tick//4*2+self.tick%2
                    image[(i//2)*8224+(i%2)*8192]=1
                # Lane zero ignores a change on lane one's sample.
                if self.tick==3:
                    image[2*8224]=1
                return image
        c=Sim()
        changes=resource_scan(c,ranges,c.snapshot,lambda:ranges)
        self.assertEqual(c.tick,8)
        self.assertEqual(list(changes.values()),[{0,8192},{0,8192},set(),set(),set(),set()])

    def test_trial_needs_independent_fighter_change(self):
        first="[BO-Wii] trial begin tick=244 game=364 port=1"
        last="[BO-Wii] trial return game=364 ok=1 ticks=1000"
        def pair(label,action):
            return "\n".join(f"[BO-Wii] {label} port={i} x=00000000 y=12345678 lr=3f800000 action={i*action}"
                             for i in (0,1))
        a=pair("trial sample game=364",3)
        b=pair("pose frame=364",1)
        log="\n".join((first,a,last,b))
        self.assertEqual(matrix.correction_trial(log)["port"],1)
        for bad in (log.replace(first,""),log.replace("port=1","port=0",1),
                    log.replace("ok=1","ok=0"),log.replace("ticks=1000","ticks=0"),
                    log.replace("action=3","action=1"),log.replace(b,""),
                    b+"\n"+log,log+"\n"+a,log.replace(a,b)):
            with self.assertRaises(ValueError):
                matrix.correction_trial(bad)

    def test_sparse_capture(self):
        rows=[f"[BO-Wii] sparse tick={t+d} depth={d} image=1409024 hot=310 "
              f"bytes={600000+d} peak=400000 scan=100 build=400 init=300\n"
              for t in (240,540) for d in (4,6,7,*range(8,65,8))]
        log="".join(rows)
        self.assertEqual(len(matrix.sparse_windows(log,605)),22)
        smaller=log.replace("hot=310","hot512=800")
        self.assertEqual(len(matrix.sparse_windows(smaller,605)),22)
        for bad in (smaller.replace("hot512=800","hot=310",1),
                    smaller.replace("800","1500"),smaller.replace("hot512","hot256")):
            with self.assertRaises(ValueError):
                matrix.sparse_windows(bad,605)
        long=rows[:11]+[rows[10].replace("304 depth=64",f"{240+k} depth={k}")
                        for k in range(72,257,8)]
        self.assertEqual(len(matrix.sparse_windows("".join(long),497,stress=True)),35)
        for shortened in (long[:11],long[:-1],long[:12]+long[13:]):
            with self.assertRaises(ValueError):
                matrix.sparse_windows("".join(shortened),497,stress=True)
        self.assertEqual(len(matrix.sparse_windows("".join(rows[:12]),546)),12)
        for invalid in ("",log+rows[0],log.replace(rows[2],""),log.replace(rows[10],""),
                        log+"[BO-Wii] sparse rejected tick=536 step=0",
                        log.replace("600006","753665"),log.replace("600006","600003"),
                        log.replace("hot=310","hot=800"),log.replace("peak=400000","peak=0"),
                        log.replace("depth=6","depth=7"),log.replace("init=300","init=301",1)):
            with self.assertRaises(ValueError):
                matrix.sparse_windows(invalid,605)

    def test_round_totals(self):
        sample=("delay setting=-1 ping=80 frames=1 lead=0 early=1\n"
                "totals ticks=4 startup=50 peak=35 over16=2 over33=1 waited=3 ms=105\n"
                "prediction repeat=2 misses=1 helped=2 hurt=1 hints=3 sent=4 taken=2 queued=2\n"
                + "".join(f"confirmed frame={i} hash=01\n" for i in range(4)))
        totals=matrix.round_totals(sample)
        self.assertEqual(totals["waitAfterStartMs"],55)
        self.assertEqual(totals["misses"],1)
        for a,b in (("ticks=4","ticks=3"),("frame=2","frame=1"),("over33=1","over33=0"),
                    ("early=1","early=0"),("lead=0","lead=1"),("hints=3","hints=0"),
                    ("misses=1","misses=2"),("ms=105","ms=100"),("totals","partial")):
            with self.subTest(a=a),self.assertRaises(ValueError):
                matrix.round_totals(sample.replace(a,b))

    def test_refresh(self):
        import json
        from desktop_peer import refresh_sample
        with tempfile.TemporaryDirectory() as root:
            ev=Path(root)
            original=[[120,0],[121,2]]
            latest=[[n,0] for n in range(120,129)]
            path=ev/"frames.json"
            path.write_text(json.dumps(original))
            for bad in ([],latest[:-1],latest[1:],latest[:1]+latest,latest[:1]+latest[2:]):
                with self.assertRaises(ValueError):
                    refresh_sample(ev,bad)
                self.assertEqual(json.loads(path.read_text()),original)
            refresh_sample(ev,latest)
            self.assertEqual(json.loads(path.read_text()),latest[:2])
            self.assertEqual(json.loads((ev/"frames-before-refresh.json").read_text()),original)

    def test_lookup_collisions(self):
        from mixed_trace import check_lookups
        a="lookup p=0 entry=00010000 object=00010056 same=1 type=abcd"
        b="lookup p=1 entry=00020001 object=00010063 same=1 type=abcd"
        check_lookups(a+"\n"+b)
        for other in ("",a,b+b,b.replace("same=1","same=0"),
                      b.replace("10063","10056"),b.replace("20001","10000")):
            with self.assertRaises(ValueError):
                check_lookups(a+"\n"+other)

    def test_partial_rematch_keeps_both_traces(self):
        from stock_pair import split_evidence
        with tempfile.TemporaryDirectory() as root:
            ev=Path(root)
            (ev/"0").mkdir()
            (ev/"0/network.log").write_text("first[BO-Wii] rematch game=2simulation aborted")
            (ev/"pc-passes.bin.host.m0").write_bytes(b"game one")
            split_evidence(ev)
            self.assertEqual((ev/"game1/0/network.log").read_text(),"first")
            self.assertEqual((ev/"game2/0/network.log").read_text(),"simulation aborted")
            self.assertEqual((ev/"game1/pc-passes.bin.host.m0").read_bytes(),b"game one")
            self.assertFalse(list((ev/"game2").glob("pc-passes*")))

    def test_reject_faults_after_matching_samples(self):
        with tempfile.TemporaryDirectory() as root:
            path=Path(root)/"0"
            path.mkdir()
            raw=f"Evidence {root}\nPASS both sessions retained and PC survives game logout\nPASS desktop barrier\n"
            trace=dict(differences=0, missingFrames=0, rngDifferences=0)
            pads=dict(firstMismatch=None, compared=720)
            with patch.object(matrix,"audit",return_value=trace), \
                 patch.object(matrix,"pad_checks",return_value=pads), \
                 patch.object(matrix,"check_journal",return_value={}):
                start="desktop started ms=450 syncs=4\n"
                def run(log, suffix="", code=0):
                    (path/"network.log").write_text(log)
                    return matrix.summarize(code,raw+suffix)["passed"]
                self.assertTrue(run(start))
                rejected=matrix.summarize(0,raw,sparse=True)
                self.assertFalse(rejected["passed"])
                self.assertTrue(rejected["sampleAgreement"])
                self.assertIn("captureError",rejected["games"][0])
                self.assertFalse(run(start+"[BO-Wii] sparse unavailable tick=230"))
                self.assertTrue(run(start))
                self.assertFalse(run(start,code=1))
                candidate="\nDesktop test REL SHA256 "+"b"*64+"\n"
                success="Desktop diagnostic 0 memory warnings []\n"
                self.assertTrue(run(start,candidate+success))
                for bad in (candidate,candidate+success*2,candidate+success.replace("0","1"),
                            candidate+success+"Desktop memory Unhandled Exception",
                            candidate.replace("bbb","ZZZ")+success):
                    self.assertFalse(run(start,bad))
                self.assertFalse(run(start,"Desktop memory Invalid read PC = 0x800cd284."))
                for status in ("","task mismatch","simulation aborted","desktop start failed",
                               "Unhandled Exception","Invalid read","Invalid write",
                               "Warning: Unable to resolve read address 14000000 PC 80cb6c10",start):
                    with self.subTest(status=status):
                        self.assertFalse(run(start+status if status else ""))


if __name__=="__main__":
    unittest.main()
