# The rules of a code block (PPOnline/include/wii/block.h): a directory PPOnlineX with source/ and a Makefile of
#     TARGET := PPOnlineX
#     RELID := a number of its own (20563 and up)
#     DOL_NAMES := the game's functions it calls by name (each gets a stub: the block is out of a branch's reach)
#     BLOCK_FLAGS := its own -D
#     include $(TOPDIR)/PPOnlineModule.mk
# the dependency rule is fixed so incremental builds work (upstream writes the linked object into the .d file).
include $(TOPDIR)/lib/base_rules

#---------------------------------------------------------------------------------
# Clear the implicit built in rules
#---------------------------------------------------------------------------------
.SUFFIXES:
#---------------------------------------------------------------------------------

BUILD		:=	build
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
			   -u _prolog -u _epilog -u _unresolved -fno-rtti -Oz
CXXFLAGS	:= $(CCFLAGS) $(BLOCK_FLAGS)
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
export OFILES_SOURCES := dol_stubs.o $(CPPFILES:.cpp=.o) $(CFILES:.c=.o) $(sFILES:.s=.o) $(SFILES:.S=.o)
export OFILES := $(OFILES_BIN) $(OFILES_SOURCES)

export HFILES := $(addsuffix .h,$(subst .,_,$(BINFILES)))

# For REL linking
export LDFILES		:= $(foreach dir,$(SOURCES),$(notdir $(wildcard $(dir)/*.ld)))
export MAPFILE		:= $(LIB)/BrawlHeaders/RSBE01.lst $(TOPDIR)/PPOnline/EXTRA.lst
export DOL_NAMES
export DOL_MAP		:= $(CURDIR)/$(BUILD)/dol_calls.lst
export LCF			:= $(TOPDIR)/rel.lcf

#---------------------------------------------------------------------------------
# build a list of include paths
#---------------------------------------------------------------------------------
export INCLUDE	:=	-I$(TOPDIR)/PPOnline/include -I$(TOPDIR)/PPOnline/source/wii $(foreach dir,$(INCLUDES),-I$(CURDIR)/$(dir)) \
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
CXXFLAGS += -DMEM2_END=$(if $(filter 1,$(WII_NATIVE)),0x93400000,0x94000000) # PPOnline/Makefile
# A Wii that plays against the servers of this PC (harness/tests/test_wii_online.py); never a release.
ifeq ($(WII_LOCAL),1)
CXXFLAGS += -DWII_LOCAL=1
endif
ifeq ($(WII_NATIVE),1)
include $(TOPDIR)/PPOnlineWii.mk
CXXFLAGS += -DWII_NATIVE=1
ifeq ($(WII_PLAYER),1)
CXXFLAGS += -DWII_PLAYER=1
endif
ifeq ($(WII_PREVIEW),1)
CXXFLAGS += -DWII_PREVIEW=1
endif
endif
FLAGS_STAMP := $(DEPSDIR)/flags.stamp
FLAGS_NOW := $(strip $(CC) $(CXXFLAGS) $(LDFLAGS) $(LDFILES) $(DOL_NAMES))
ifneq ($(strip $(shell cat '$(FLAGS_STAMP)' 2>/dev/null)),$(FLAGS_NOW))
$(shell printf '%s' '$(FLAGS_NOW)' > '$(FLAGS_STAMP)')
endif
$(OFILES_SOURCES) $(OUTPUT).elf : $(FLAGS_STAMP)

# One stub a game function, as PPOnline/source/dol_calls.cpp makes them: assembly only, kept out of LTO.
$(DOL_MAP): $(MAPFILE) $(FLAGS_STAMP)
	@sed -n $(foreach n,$(DOL_NAMES),-e 's/:$(n)\r*$$/:__dol_$(n)/p') $(MAPFILE) > $@
# bash: another sh's echo (Linux's dash) turns the \\n into line ends.
dol_stubs.cpp: SHELL := bash
dol_stubs.cpp: $(FLAGS_STAMP)
	@echo 'asm(".section .text.dol,\"ax\",@progbits\n"' > $@
	@for n in $(DOL_NAMES); do echo "\".globl $$n\\n.type $$n, @function\\n$$n:\\n lis 12, __dol_$$n@ha\\n addi 12, 12, __dol_$$n@l\\n mtctr 12\\n bctr\\n\"" >> $@; done
	@echo '".previous\n");' >> $@
dol_stubs.o: CXXFLAGS += -fno-lto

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
