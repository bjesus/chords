project('chords', 'c',
  version: '0.5.0',
  meson_version: '>= 1.9.0',
)

gtk4_dep = dependency('gtk4')
adw_dep = dependency('libadwaita-1')

custom_target('gschemas.compiled',
  input: 'data/io.github.bjesus.Chords.gschema.xml',
  output: 'gschemas.compiled',
  command: ['glib-compile-schemas', '--targetdir=@OUTDIR@', meson.project_source_root() / 'data'],
  install: true,
  install_dir: get_option('datadir') / 'glib-2.0' / 'schemas',
)
install_data(
  'data/io.github.bjesus.Chords.gschema.xml',
  install_dir: get_option('datadir') / 'glib-2.0' / 'schemas',
)
install_data(
  'data/io.github.bjesus.Chords.metainfo.xml',
  install_dir: get_option('datadir') / 'metainfo',
)
install_data(
  'data/io.github.bjesus.Chords.svg',
  install_dir: get_option('datadir') / 'icons' / 'hicolor' / 'scalable' / 'apps',
)

cargo_lib = meson.project_source_root() / 'target' / get_option('cargo_target') / 'release' / 'libchords.a'

executable('chords',
  'android_main.c',
  dependencies: [gtk4_dep, adw_dep],
  link_args: [cargo_lib, '-ldl', '-lm', '-llog'],
  android_exe_type: 'application',
  install: true,
)
