CC ?= cc
CFLAGS ?= -O2 -Wall -Wextra
PKGS = gtk4 gtk4-layer-shell-0

all: lockin-overlay

lockin-overlay: main.c
	$(CC) $(CFLAGS) main.c -o lockin-overlay $$(pkg-config --cflags --libs $(PKGS))

clean:
	rm -f lockin-overlay

.PHONY: all clean
