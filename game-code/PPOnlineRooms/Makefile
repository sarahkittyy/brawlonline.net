# Rooms as a code block: source/rooms_module.cpp.
TARGET := PPOnlineRooms
RELID := 20564
DOL_NAMES := OSCreateThread OSResumeThread OSSleepTicks OSReport IOS_Open IOS_Close IOS_Ioctl IOS_Ioctlv
ENET_DIR := $(TOPDIR)/../dolphin/Externals/enet/enet
ENET_UNITS := host list packet peer protocol
ENET_FLAGS := -Oz -I$(TOPDIR)/PPOnline/include/wii/compat -I$(ENET_DIR)/include
BLOCK_FLAGS := -DWII_ROOMS_BLOCK=1 $(ENET_FLAGS)
include $(TOPDIR)/PPOnlineModule.mk
