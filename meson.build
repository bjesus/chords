project('chords', 'c',
  version: '0.5.0',
  meson_version: '>= 1.9.0',
)

gtk4_dep = dependency('gtk4')
adw_dep = dependency('libadwaita-1')

install_data(
  'data/io.github.bjesus.Chords.gschema.xml',
  install_dir: get_option('datadir') / 'glib-2.0' / 'schemas',
  install_tag: 'runtime',
)
install_data(
  'data/io.github.bjesus.Chords.metainfo.xml',
  install_dir: get_option('datadir') / 'metainfo',
)
install_data(
  'data/io.github.bjesus.Chords.svg',
  install_dir: get_option('datadir') / 'icons' / 'hicolor' / 'scalable' / 'apps',
  install_tag: 'runtime',
)

cargo_lib = meson.project_source_root() / 'target' / get_option('cargo_target') / 'release' / 'libchords.a'

executable('chords',
  'android_main.c',
  dependencies: [gtk4_dep, adw_dep],
  link_args: [cargo_lib, '-ldl', '-lm', '-llog'],
  android_exe_type: 'application',
  install: true,
)
