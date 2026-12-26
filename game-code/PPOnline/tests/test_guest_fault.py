import json
import tempfile
import unittest
from pathlib import Path
from guest_fault import capture

class Records(unittest.TestCase):
    def test_capture(self):
        with tempfile.TemporaryDirectory() as folder:
            path=Path(folder)/"guest-fault.json"
            self.assertIsNone(capture("no fault",folder))
            self.assertFalse(path.exists())
            log="Invalid read PC: 00000001\n"
            self.assertEqual(capture(log,folder)["registers"],{"PC":1})
            log+="".join(f"[BO-Wii] confirmed frame={i}\n" for i in range(12))
            log+="postgame\n"*12000+"[BO-Wii] confirmed frame=1234567890\n"
            log+="Unhandled Exception SRR0=0x80123456 GPR32=deadbeef LR: abcdef01 playKey=private chat=text"
            log+=" "*5000+"DAR=12345678"
            data=capture(log,folder)
            self.assertEqual(data,dict(version=1,kind=2,confirmed=list(range(4,12)),
                                       registers=dict(SRR0=0x80123456,LR=0xabcdef01)))
            self.assertEqual(json.loads(path.read_text()),data)
