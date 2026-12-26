"""Verify the memory selection used by the isolated Dolphin probes."""
import json
import re
import struct
import unittest
from pathlib import Path
from region_audit import combine,mailbox


class Selection(unittest.TestCase):
    def test_holes(self):
        self.assertEqual(combine([(10,30),(0,20),(30,31),(45,50)],
                                 [(4,5),(6,8),(20,46),(7,9)]),
                         [(0,4),(5,6),(9,20),(46,50)])
        with self.assertRaises(ValueError):
            combine([(1,1)])
        with self.assertRaises(ValueError):
            combine([(1,2)],[(3,2)])

    def test_mailbox(self):
        for version,size in enumerate([128]*5+[200,240,244,248,384,416,420],4):
            buf=bytearray(2048)
            struct.pack_into(">4s8H",buf,8,b"PPOM",version,2040,64,1040,36,28,1104,size)
            self.assertEqual(mailbox(buf),(72,1112+size))
            self.assertIsNone(mailbox(buf[:-1]))
            buf[27]^=1
            self.assertIsNone(mailbox(buf))

    def test_static_subset(self):
        base=Path(__file__).resolve().parents[1]
        path=base.parents[1]/"dolphin/Data/Sys/Rollback/gp-v29.json"
        src=(base/"include/wii/static_regions.h").read_text()
        selected=[(int(a,16),int(a,16)+int(n,16))
                  for a,n in re.findall(r"[{](0x\w+),(0x\w+)[}]",src)]
        self.assertEqual(len(selected),46)
        self.assertEqual(sum(y-x for x,y in selected),15264)
        self.assertEqual(sum((y-x+63)&~63 for x,y in selected),16192)
        for x,y in selected:
            self.assertTrue(0x80004000<=x<y<=0x81800000 and x%4==y%4==0)
        if path.exists():
            spec=json.loads(path.read_text())
            def spans(key):
                return [(int(a,16),int(a,16)+int(n,16)) for a,n,*_ in spec[key]]
            skip={0x800030C8,0x805B4E80,0x935F0000,0x805A7400,0x805BF860,0x805CA1C0,0x8049EDD8}
            self.assertEqual(selected,combine([p for p in spans("add") if p[0] not in skip],
                                              spans("remove")+spans("exclude")))


if __name__=="__main__":
    unittest.main()
