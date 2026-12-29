CXX ?= g++
CC ?= gcc
CXXFLAGS ?= -O2 -Wall -Wextra -std=c++17
CFLAGS ?= -O2 -Wall -Wextra
PROTO_XML := proto/hyprland-toplevel-export-v1.xml
PROTO_H := proto/hyprland-toplevel-export-v1-client-protocol.h
PROTO_C := proto/hyprland-toplevel-export-v1-protocol.c
PROTO_O := proto/hyprland-toplevel-export-v1-protocol.o

.PHONY: all clean

all: lockin-grab

$(PROTO_H): $(PROTO_XML)
	wayland-scanner client-header $< $@

$(PROTO_C): $(PROTO_XML)
	wayland-scanner private-code $< $@

$(PROTO_O): $(PROTO_C) $(PROTO_H)
	$(CC) $(CFLAGS) -Iproto -c -o $@ $<

lockin-grab: main.cpp $(PROTO_H) $(PROTO_O)
	$(CXX) $(CXXFLAGS) -Iproto main.cpp $(PROTO_O) -o $@ $$(pkg-config --cflags --libs wayland-client)

clean:
	rm -f lockin-grab $(PROTO_H) $(PROTO_C) $(PROTO_O)
