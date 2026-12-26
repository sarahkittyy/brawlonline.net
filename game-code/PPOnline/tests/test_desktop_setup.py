"""Negative controls for emulator setup comparison."""
import unittest
from desktop_peer import compare_setup


class SetupTest(unittest.TestCase):
    def test_match(self):
        prefix="00"*133
        data="0a"*4
        text=f"[BO-Wii] setup prefix={prefix}\n[BO-Wii] code bytes=4\n[BO-Wii] code offset=0 data={data}\n"
        self.assertEqual(compare_setup(text*2,prefix+data),137)
        for malformed in ("",text[:-4],text.replace("bytes=4","bytes=-1"),
                          text.replace("offset=0","offset=1"),text+text.replace("0a","0b")):
            with self.assertRaises(ValueError):
                compare_setup(malformed,prefix+data)
        for i in range(137):
            wrong=bytearray.fromhex(prefix+data)
            wrong[i]^=1
            with self.assertRaises(ValueError):
                compare_setup(text,wrong.hex())


if __name__=="__main__":
    unittest.main()
