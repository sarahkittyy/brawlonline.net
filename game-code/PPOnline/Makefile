# PPOnline: Slippi-style online menus for P+ (Syriinge 0.6 plugin). Based on Brawlback-Online/Makefile;
# the dependency rule is fixed so incremental builds work (upstream writes the linked object into the .d file).
include $(TOPDIR)/lib/base_rules

#---------------------------------------------------------------------------------
# Clear the implicit built in rules
#---------------------------------------------------------------------------------
.SUFFIXES:
#---------------------------------------------------------------------------------

#---------------------------------------------------------------------------------
# TARGET is the name of the output
# BUILD is the directory where object files & intermediate files will be placed
# SOURCES is a list of directories containing source code
# INCLUDES is a list of directories containing extra header files
#---------------------------------------------------------------------------------
# VARIANT: which builds of the game the plugin is for (include/variant.h): pplus (Project+
# itself; PPOnlineMain), pex (P+ v3.2 with BrawlEx: Project+ Ex, Cobalt; PPOnlineMain-pex) or
# rex (an older P+ with BrawlEx and its own menus: REX; PPOnlineMain-rex). Each has its own
# objects (build, build-pex, build-rex); game-code/build.sh makes all three.
VARIANT		?=	pplus
ifeq ($(filter $(VARIANT),pplus pex rex),)
$(error VARIANT is pplus, pex or rex, not "$(VARIANT)")
endif
VSUFFIX		:=	$(if $(filter pplus,$(VARIANT)),,-$(VARIANT))
VDEFINE_pplus	:=
VDEFINE_pex	:=	-DPPON_VARIANT_PEX
VDEFINE_rex	:=	-DPPON_VARIANT_REX
TARGET		:=	PPOnlineMain$(VSUFFIX)
RELID		:=  20560
BUILD		:=	build$(VSUFFIX)
SOURCES		:=	source $(wildcard source/*) ../lib/BrawlHeaders/PowerPC_EABI_Support/Runtime/Src/
INCLUDES	:=	include

#---------------------------------------------------------------------------------
# options for code generation
#---------------------------------------------------------------------------------
CC 		:= $(LLVMPREFIX)/bin/clang
CXX		:= $(LLVMPREFIX)/bin/clang
LD 		:= $(LLVMPREFIX)/bin/ld.lld

CCFLAGS		:= -target powerpc-gekko-ibm-kuribo-eabi -fuse-ld=lld \
			   -nostdlib -nodefaultlibs -fno-addrsig -fno-exceptions \
			   -fno-c++-static-destructors -fno-use-cxa-atexit \
			   -r -flto -ffast-math -fpermissive -fno-unwind-tables -finline-functions -fdeclspec \
			   -u _prolog -u _epilog -u _unresolved
# No -mlongcall (until 2026-11-03): calls inside the plugin are plain `bl`, the game's functions
# called by name go through source/dol_calls.cpp's stubs (about 18 KB less).
CCFLAGS		+= $(VDEFINE_$(VARIANT))
CXXFLAGS	:= $(CCFLAGS)
LDFLAGS		:= -T $(TOPDIR)/test.ld --unresolved-symbols=ignore-all -e _prolog -r

#---------------------------------------------------------------------------------
# no real need to edit anything past this point unless you need to add additional
# rules for different file extensions
#---------------------------------------------------------------------------------
ifneq ($(BUILD),$(notdir $(CURDIR)))
#---------------------------------------------------------------------------------

export OUTPUT	:=	$(CURDIR)/$(TARGET)

export VPATH	:=	$(foreach dir,$(SOURCES),$(CURDIR)/$(dir)) \
			$(foreach dir,$(DATA),$(CURDIR)/$(dir))

export DEPSDIR	:=	$(CURDIR)/$(BUILD)

#---------------------------------------------------------------------------------
# automatically build a list of object files for our project
#---------------------------------------------------------------------------------
CFILES		:=	$(foreach dir,$(SOURCES),$(notdir $(wildcard $(dir)/*.c)))
CPPFILES	:=	$(foreach dir,$(SOURCES),$(notdir $(wildcard $(dir)/*.cpp)))
sFILES		:=	$(foreach dir,$(SOURCES),$(notdir $(wildcard $(dir)/*.s)))
SFILES		:=	$(foreach dir,$(SOURCES),$(notdir $(wildcard $(dir)/*.S)))
BINFILES	:=	$(foreach dir,$(DATA),$(notdir $(wildcard $(dir)/*.*)))

#---------------------------------------------------------------------------------
# use CXX for linking C++ projects, CC for standard C
#---------------------------------------------------------------------------------

export OFILES_BIN	:=	$(addsuffix .o,$(BINFILES))
export OFILES_SOURCES := $(CPPFILES:.cpp=.o) $(CFILES:.c=.o) $(sFILES:.s=.o) $(SFILES:.S=.o)
export OFILES := $(OFILES_BIN) $(OFILES_SOURCES)

export HFILES := $(addsuffix .h,$(subst .,_,$(BINFILES)))

# For REL linking
export LDFILES		:= $(foreach dir,$(SOURCES),$(notdir $(wildcard $(dir)/*.ld)))
export MAPFILE		:= $(LIB)/BrawlHeaders/RSBE01.lst $(CURDIR)/EXTRA.lst
# The game's functions called by name, each through its stub (source/dol_calls.cpp, a `DOL(name)`
# a line), and their entries in MAPFILE again as __dol_<name>, the stubs' targets.
export DOL_NAMES	:= $(patsubst DOL(%),%,$(filter-out DOL(name),$(filter DOL(%),$(shell cat $(CURDIR)/source/dol_calls.cpp))))
export DOL_MAP		:= $(CURDIR)/$(BUILD)/dol_calls.lst
export LCF			:= $(TOPDIR)/rel.lcf

#---------------------------------------------------------------------------------
# build a list of include paths
#---------------------------------------------------------------------------------
export INCLUDE	:=	$(foreach dir,$(INCLUDES),-I$(CURDIR)/$(dir)) \
			-I$(CURDIR)/$(BUILD) -iquote \
			-I$(LIB)/PowerPC_EABI_Support/Runtime/Inc \
			-I$(LIB)/BrawlHeaders/Brawl/Include \
			-I$(LIB)/BrawlHeaders/nw4r/include \
			-I$(LIB)/BrawlHeaders/OpenRVL/include/ \
			-I$(LIB)/BrawlHeaders/OpenRVL/include/MetroTRK \
			-I$(LIB)/BrawlHeaders/OpenRVL/include/revolution \
			-I$(LIB)/BrawlHeaders/OpenRVL/include/RVLFaceLib \
			-I$(LIB)/BrawlHeaders/OpenRVL/include/stl \
			-I$(LIB)/BrawlHeaders/std/Include \
			-I$(LIB)/BrawlHeaders/utils/include \
			-I$(SYRIINGE)/include

#---------------------------------------------------------------------------------
# build a list of library paths
#---------------------------------------------------------------------------------

export OUTPUT	:=	$(CURDIR)/$(TARGET)
.PHONY: $(BUILD) clean_target

#---------------------------------------------------------------------------------
$(BUILD):
	@[ -d $@ ] || mkdir -p $@
	@$(MAKE) --no-print-directory -C $(BUILD) -f $(CURDIR)/Makefile


#---------------------------------------------------------------------------------
clean:
	@echo clean ...
	@rm -fr $(BUILD) $(OUTPUT).elf $(OUTPUT).rel $(OUTPUT).map $(OUTPUT)-dolphin.map

#---------------------------------------------------------------------------------
else

DEPENDS	:=	$(OFILES:.o=.d)

#---------------------------------------------------------------------------------
# main targets
#---------------------------------------------------------------------------------
$(OUTPUT).rel: $(OUTPUT).elf $(MAPFILE) $(DOL_MAP)
$(OUTPUT).elf: $(LDFILES) $(OFILES)

$(OFILES_SOURCES) : $(HFILES)

# Objects are rebuilt when the flags change (make itself only looks at the sources): an object
# left from an older build is linked as it is, and with LTO its functions keep the flags they
# were compiled with. One compiled before -mlongcall (2026-10-10) kept a relative branch to
# the DOL's sscanf out of the plugin (Syringe::Version in rel.cpp), which cannot reach MEM2;
# a link-time -mattr does not change that (each function carries its own target features).
FLAGS_STAMP := $(DEPSDIR)/flags.stamp
FLAGS_NOW := $(strip $(CC) $(CXXFLAGS) $(LDFLAGS) $(LDFILES) $(DOL_NAMES))
ifneq ($(strip $(shell cat '$(FLAGS_STAMP)' 2>/dev/null)),$(FLAGS_NOW))
$(shell printf '%s' '$(FLAGS_NOW)' > '$(FLAGS_STAMP)')
endif
$(OFILES_SOURCES) $(OUTPUT).elf : $(FLAGS_STAMP)

# The stubs' targets (dol_calls.cpp): each name's map entry again, as __dol_<name>.
$(DOL_MAP): $(MAPFILE) $(FLAGS_STAMP)
	@sed -n $(foreach n,$(DOL_NAMES),-e 's/:$(n)\r*$$/:__dol_$(n)/p') $(MAPFILE) > $@

# The plugin shares P+'s 64 KB Syringe heap with sy_core and P+'s own plugins and must fit in
# what they leave (docs/game-code.md section 2, "Heap budget"). Every file is built for size,
# -Oz: with the ranked merge (2026-10-08) the -Os build (0x95D0 bytes of .text) no longer loaded
# ("Can't Alloc Heap Buffer 0000b44c" against 0xb2e0 free); -Oz gives 0x8998.
boot_menu.o ppom.o match_hud.o: CXXFLAGS += -Oz

# REL linking
%.rel: %.elf
	@echo output ... $(notdir $@)
	$(SILENTCMD)$(ELF2REL) $< -s $(MAPFILE) $(DOL_MAP) --rel-id $(RELID)

%.elf:
	@echo linking ... $(notdir $@)
	$(SILENTCMD)$(LD) $(filter-out %.stamp,$^) $(LDFLAGS) -Map $(OUTPUT).map -o $@


#---------------------------------------------------------------------------------
# object files
#---------------------------------------------------------------------------------
# Size, too: P+'s Syringe heap leaves PPOnline about 0xB2E0 bytes (text + data + bss); with the
# connect-code keypad, the status line layout and the online rules (2026-10-08) the -O0 build
# of these files no longer fitted ("gfModule::create Error : Can't Alloc Heap Buffer" in the
# boot log). They hold no frame-layout tricks (their hooks are naked functions).
code_entry.o online_menu.o online_match.o stage_legal.o anyone_menu.o online.o rel.o netmenu.o: CXXFLAGS += -Oz
# The rules menu's MATCH SETUP and SPECIAL pages and All-Star (2026-10-27; docs/design/special-rules.md).
rules_pages.o special_box.o all_star.o page_hints.o: CXXFLAGS += -Oz
# The room CSS and its rules menu (2026-10-27: with the rules menu's pages the plugin no longer left
# the Network heap room for the biggest costume, bug #75; test_online_big_costumes.py).
room_css.o room_rules.o room_play.o rules_button.o: CXXFLAGS += -Oz
# The other players' cursors on the stage select (2026-10-29), and with them the stage select's
# cards and the menus' labels, -O0 until then (about 10 KB less): the plugin had grown about 32 KB
# since bug #75's 40 KB of room (2026-10-21), and with the cursors at -O0 too the biggest costume
# no longer loaded (test_online_big_costumes.py). Not stage_switch.o then: at -Oz its cursor frame's
# place came out wrong (test_room_stage_switch.py; below).
sss_cursors.o sss_portraits.o labels.o: CXXFLAGS += -Oz
# Potato mode (2026-11-01): -Oz from the start, for the same heap room.
potato.o: CXXFLAGS += -Oz
# Any screen shape (2026-11-13): the same.
local_aspect.o: CXXFLAGS += -Oz
# Gecko Codes (2026-11-28 screen shake, 11-30 red flash on a missed L-cancel): the same.
screen_shake.o red_flash.o: CXXFLAGS += -Oz
# The build's own tables and layout (2026-11-14): -Oz from the start, for heap room.
build.o layout.o: CXXFLAGS += -Oz
# What only some kinds of build have (source/variant, include/variant.h; 2026-11-17): the same.
brawlex.o old_stage_select.o models_by_name.o other_fonts.o rebuild_rules.o restore_online.o word_buttons.o: CXXFLAGS += -Oz
# The waiting room (2026-11-03): -O0 until a 2v2 party's pair room grew the plugin about 3.5 KB and
# the biggest costume no longer loaded (test_online_big_costumes.py); at -Oz the plugin is back to
# its size before (test_waiting_room.py, test_twos_pair_room.py).
training_room.o: CXXFLAGS += -Oz
# The harness's call aid (2026-11-03, about 0.2 KB less) and the plugin's memcpy/memset (assembly).
# And the stage switch (6.5 KB less): its cursor frame's wrong place at -Oz (2026-10-29) was a
# division by -7 that Dolphin's JIT gets wrong (stage_switch.cpp tileOffset, reltool.py check).
rpc.o far_mem.o stage_switch.o: CXXFLAGS += -Oz
# The game's functions' stubs: assembly only, kept out of LTO.
dol_calls.o: CXXFLAGS += -fno-lto

%.o: %.cpp
#	$(info $<)
	$(SILENTMSG) $(notdir $<)
	$(SILENTCMD)$(CXX) $(CXXFLAGS) -MMD -MP -MF $(DEPSDIR)/$*.d -c $< $(INCLUDE) -o $@

%.o: %.c
#	$(info $<)
	$(SILENTMSG) $(notdir $<)
	$(SILENTCMD)$(CC) $(CCFLAGS) -MMD -MP -MF $(DEPSDIR)/$*.d -c $< $(INCLUDE) -o $@

-include $(DEPENDS)

#---------------------------------------------------------------------------------
endif
#---------------------------------------------------------------------------------
