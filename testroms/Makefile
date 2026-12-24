# SPDX-License-Identifier: Apache-2.0
# Builds every test ROM into build/ and writes build/SHA256SUMS. Run it through
# scripts/build_testroms.sh so the toolchain is the pinned BlocksDS image.
# Built ROMs are never committed (AGENTS.md section 3.1); build/ is git-ignored.
WONDERFUL ?= /opt/wonderful
GCC_BIN := $(WONDERFUL)/toolchain/gcc-arm-none-eabi/bin
AS := $(GCC_BIN)/arm-none-eabi-as
LD := $(GCC_BIN)/arm-none-eabi-ld
OBJCOPY := $(GCC_BIN)/arm-none-eabi-objcopy
NDSTOOL := $(WONDERFUL)/thirdparty/blocksds/core/tools/ndstool/ndstool

# The libnds ROMs (C, built with the SDK in the pinned image). They use BlocksDS's stock ARM7 core.
BLOCKSDS := $(WONDERFUL)/thirdparty/blocksds/core
CC := $(GCC_BIN)/arm-none-eabi-gcc
CROMS := console wifi
# The SDK's libraries a ROM links besides libnds: LIBS_<rom>, by their names.
LIBS_wifi := dswifi

ROMS := smoke boot memmap memtime vramdisp vrambanks bgtext bgengb bgaffine bgext bglarge bgmosaic bgextpal objtext objprio objaffine objbmp objmosaic objlimit objextpal win objwin blend mbright capture capblend mmdisp sched wramcnt irq disptime ipc timers dma swi keypad divsqrt cartread savechip firmware rtc touch sound gx gxfifo gxmtx gxpoly gxedge gxdepth gxalpha gxshadow gxtoon gxedgemark gxfog gxaa gxtexpal gxtexwrap gxtexalpha gxtex4x4 gxrearbmp gxlight gxblend gxtest poweroff keyirq spupcm spuadpcm spupsg spumix spucap
OUT := build

# Per-ROM load and entry addresses: ARM9_RAM_<rom>, ARM9_ENTRY_<rom>, ARM7_RAM_<rom> and
# ARM7_ENTRY_<rom>. A ROM that sets none uses the defaults; an entry defaults to the load address.
ARM9_RAM_boot := 0x02000000
ARM9_ENTRY_boot := 0x02000100
ARM9_ENTRY_memmap := 0x02000100
ARM9_ENTRY_vramdisp := 0x02000100
ARM9_ENTRY_vrambanks := 0x02000100
ARM9_ENTRY_bgtext := 0x02000100
ARM9_ENTRY_bgengb := 0x02000100
ARM9_ENTRY_bgaffine := 0x02000100
ARM9_ENTRY_bgext := 0x02000100
ARM9_ENTRY_bglarge := 0x02000100
ARM9_ENTRY_bgmosaic := 0x02000100
ARM9_ENTRY_bgextpal := 0x02000100
ARM9_ENTRY_objtext := 0x02000100
ARM9_ENTRY_objprio := 0x02000100
ARM9_ENTRY_objaffine := 0x02000100
ARM9_ENTRY_objbmp := 0x02000100
ARM9_ENTRY_objmosaic := 0x02000100
ARM9_ENTRY_objlimit := 0x02000100
ARM9_ENTRY_objextpal := 0x02000100
ARM9_ENTRY_win := 0x02000100
ARM9_ENTRY_objwin := 0x02000100
ARM9_ENTRY_blend := 0x02000100
ARM9_ENTRY_mbright := 0x02000100
ARM9_ENTRY_capture := 0x02000100
ARM9_ENTRY_capblend := 0x02000100
ARM9_ENTRY_mmdisp := 0x02000100
ARM9_RAM_DEFAULT := 0x02000000
ARM7_RAM_DEFAULT := 0x02380000

.PHONY: all clean
all: $(OUT)/SHA256SUMS

$(OUT):
	mkdir -p $@

# One ROM: <name>/arm9.s + arm7.s + arm9.ld + arm7.ld -> build/<name>.nds
define ROM
$(OUT)/$(1).nds: $(1)/arm9.s $(1)/arm7.s $(1)/arm9.ld $(1)/arm7.ld $(wildcard common/*.inc $(1)/*.inc) | $(OUT)
	$(AS) -march=armv5te -o $(OUT)/$(1)-arm9.o $(1)/arm9.s
	$(AS) -march=armv4t -o $(OUT)/$(1)-arm7.o $(1)/arm7.s
	$(LD) -T $(1)/arm9.ld -o $(OUT)/$(1)-arm9.elf $(OUT)/$(1)-arm9.o
	$(LD) -T $(1)/arm7.ld -o $(OUT)/$(1)-arm7.elf $(OUT)/$(1)-arm7.o
	$(OBJCOPY) -O binary $(OUT)/$(1)-arm9.elf $(OUT)/$(1)-arm9.bin
	$(OBJCOPY) -O binary $(OUT)/$(1)-arm7.elf $(OUT)/$(1)-arm7.bin
	$(NDSTOOL) -c $$@ -9 $(OUT)/$(1)-arm9.bin -7 $(OUT)/$(1)-arm7.bin \
	  -r9 $(or $(ARM9_RAM_$(1)),$(ARM9_RAM_DEFAULT)) -e9 $(or $(ARM9_ENTRY_$(1)),$(or $(ARM9_RAM_$(1)),$(ARM9_RAM_DEFAULT))) \
	  -r7 $(or $(ARM7_RAM_$(1)),$(ARM7_RAM_DEFAULT)) -e7 $(or $(ARM7_ENTRY_$(1)),$(or $(ARM7_RAM_$(1)),$(ARM7_RAM_DEFAULT))) \
	  -h 0x4000
endef
$(foreach r,$(ROMS),$(eval $(call ROM,$(r))))

# One libnds ROM: <name>/main.c + the stock ARM7 -> build/<name>.nds. Flags follow the BlocksDS
# ARM9 rules; the ARM9 ELF is linked with libnds9 and the SDK's own startup files.
CFLAGS_ARM9 := -Wall -O2 -mthumb -mcpu=arm946e-s+nofp -ffunction-sections -fdata-sections \
  -D__NDS__ -D__BLOCKSDS__ -DARM9 -I$(BLOCKSDS)/libs/libnds/include \
  -specs=$(BLOCKSDS)/sys/crts/ds_arm9.specs
define CROM
$(OUT)/$(1).nds: $(1)/main.c | $(OUT)
	$(CC) $(CFLAGS_ARM9) $(LIBS_$(1):%=-I$(BLOCKSDS)/libs/%/include) -o $(OUT)/$(1)-arm9.elf $(1)/main.c \
	  $(LIBS_$(1):%=-L$(BLOCKSDS)/libs/%/lib) -L$(BLOCKSDS)/libs/libnds/lib \
	  -Wl,--start-group $(LIBS_$(1):%=-l%9) -lnds9 -lc -Wl,--end-group
	$(NDSTOOL) -c $$@ -7 $(BLOCKSDS)/sys/default_arm7/arm7.elf -9 $(OUT)/$(1)-arm9.elf
endef
$(foreach r,$(CROMS),$(eval $(call CROM,$(r))))

$(OUT)/SHA256SUMS: $(ROMS:%=$(OUT)/%.nds) $(CROMS:%=$(OUT)/%.nds)
	cd $(OUT) && sha256sum $(notdir $^) > SHA256SUMS

clean:
	rm -rf $(OUT)
