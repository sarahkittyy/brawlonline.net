# Chat and quick chat as a code block: source/chat_module.cpp.
TARGET := PPOnlineChat
RELID := 20563
DOL_NAMES := OSCreateThread OSResumeThread OSSleepTicks OSReport IOS_Open IOS_Close IOS_Ioctlv DCFlushRange free__FPv read__14gfFileIOHandleFPCcQ25Heaps8HeapTypei \
	getSize__14gfFileIOHandleFv getBuffer__14gfFileIOHandleFv release__14gfFileIOHandleFv __dt__14gfFileIOHandleFv
BLOCK_FLAGS := -DWII_CHAT_MODULE=1
ifeq ($(WII_CHAT_DEMO),1)
BLOCK_FLAGS += -DWII_CHAT_DEMO=1
endif
include $(TOPDIR)/PPOnlineModule.mk
