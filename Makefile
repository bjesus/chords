prefix ?= /usr
bindir ?= $(prefix)/bin
datadir ?= $(prefix)/share
binname = io.github.bjesus.Chords

all:
	cargo build --release

install:
	install -Dm755 target/release/chords $(DESTDIR)$(bindir)/$(binname)
	install -Dm644 data/io.github.bjesus.Chords.desktop $(DESTDIR)$(datadir)/applications/io.github.bjesus.Chords.desktop
	install -Dm644 data/io.github.bjesus.Chords.svg $(DESTDIR)$(datadir)/icons/hicolor/scalable/apps/io.github.bjesus.Chords.svg
	install -Dm644 data/io.github.bjesus.Chords.metainfo.xml $(DESTDIR)$(datadir)/metainfo/io.github.bjesus.Chords.metainfo.xml
	install -Dm644 data/io.github.bjesus.Chords.gschema.xml $(DESTDIR)$(datadir)/glib-2.0/schemas/io.github.bjesus.Chords.gschema.xml
	glib-compile-schemas $(DESTDIR)$(datadir)/glib-2.0/schemas/ 2>/dev/null || true

uninstall:
	rm -f $(DESTDIR)$(bindir)/$(binname)
	rm -f $(DESTDIR)$(datadir)/applications/io.github.bjesus.Chords.desktop
	rm -f $(DESTDIR)$(datadir)/icons/hicolor/scalable/apps/io.github.bjesus.Chords.svg
	rm -f $(DESTDIR)$(datadir)/metainfo/io.github.bjesus.Chords.metainfo.xml
	rm -f $(DESTDIR)$(datadir)/glib-2.0/schemas/io.github.bjesus.Chords.gschema.xml
	glib-compile-schemas $(DESTDIR)$(datadir)/glib-2.0/schemas/ 2>/dev/null || true
