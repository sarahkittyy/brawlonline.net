"""Isolated endpoint and packet-boundary tests. No game assets required."""
import socket
import unittest
from contextlib import ExitStack
from private_bridge import bridge,tag,LOCAL,TEST_PC

class PrivateBridgeTests(unittest.TestCase):
    def test_addresses(self):
        self.assertEqual(tag("192.168.4.2"),bytes.fromhex("42574c01c0a80402"))
        for ip in ["172.16.0.1","172.31.253.254","10.0.1.22",TEST_PC]:
            self.assertEqual(len(tag(ip)),8)
        for ip in ["172.15.0.1","172.32.0.1","10.0.0.255","10.0.0.0","127.0.0.3",
                   "0.0.0.0","192.0.2.4","::1","localhost","224.0.0.1"]:
            with self.assertRaises(ValueError):
                tag(ip)

    def test_paths(self):
        with ExitStack() as stack:
            def bind(port):
                s=stack.enter_context(socket.socket(socket.AF_INET,socket.SOCK_DGRAM))
                s.bind((LOCAL,port))
                s.settimeout(1)
                return s
            client=bind(43323)
            unrelated=bind(0)
            ports=(43314,43332)
            targets=[bind(p) for p in ports]
            with bridge(True) as counts:
                for i,p in enumerate(ports):
                    addr=TEST_PC,p
                    unrelated.sendto(b"unrelated",addr)
                    unrelated.sendto(b"unexpected",(LOCAL,43321))
                    client.sendto(bytes(1473),addr)
                    client.sendto(b"",addr)
                    for size in (1,64,1472):
                        data=bytes([i+1])*size
                        client.sendto(data,addr)
                        self.assertEqual(targets[i].recvfrom(2048),(data,(LOCAL,43321)))
                        targets[i].sendto(data,(LOCAL,43321))
                        self.assertEqual(client.recvfrom(2048),(data,addr))
            self.assertEqual(counts,[3]*4)

if __name__=="__main__":
    unittest.main()
