# What a console tells the matchmaking server: the Brawl Online release it is built from (tools/wii/release.py) and the
# netcode of the core beside it. A new netcode so makes new files for the Wii by itself.
WII_VERSION ?= 0.0.0
WII_NETCODE := $(shell sed -n 's/^constexpr u32 NETCODE_VERSION = \([0-9]*\);.*/\1/p' $(TOPDIR)/../core/include/BrawlOnline/Engine.h)
ifeq ($(WII_NETCODE),)
$(error No NETCODE_VERSION in core/include/BrawlOnline/Engine.h)
endif
# A console on the test bench (tools/wii/bench.py): its server is the staging one at WII_BENCH (an address as a number,
# 0xC0A800E2), and that PC, and no other, may press its buttons, read its memory and time it. Never a release.
ifneq ($(WII_BENCH),)
CXXFLAGS += -DWII_BENCH=$(WII_BENCH) -DWII_BENCH_MM=$(WII_BENCH_MM) -DWII_BENCH_SITE=\"$(WII_BENCH_SITE)\"
endif
CXXFLAGS += -DWII_VERSION=\"$(WII_VERSION)\" -DWII_NETCODE=$(WII_NETCODE)
