# Input and picture tester for the lab's software console (libnx, no system content)
include $(DEVKITPRO)/libnx/switch_rules

TARGET   := input-tester
ARCH     := -march=armv8-a+crc+crypto -mtune=cortex-a57 -mtp=soft -fPIE
CFLAGS   := -g -Wall -O2 -ffunction-sections $(ARCH) -D__SWITCH__ -I$(LIBNX)/include
LDFLAGS  := -specs=$(DEVKITPRO)/libnx/switch.specs -g $(ARCH) -Wl,-Map,$(TARGET).map
LIBS     := -L$(LIBNX)/lib -lnx -lm

all: $(TARGET).nro

$(TARGET).elf: source/main.o
	$(CC) $(LDFLAGS) source/main.o $(LIBS) -o $@

source/main.o: source/main.c
	$(CC) $(CFLAGS) -c $< -o $@

$(TARGET).nro: $(TARGET).elf
	nacptool --create "Input tester" "Grizzco Lab" "1.0" $(TARGET).nacp
	elf2nro $< $@ --nacp=$(TARGET).nacp
