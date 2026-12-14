project('yarix-unix', 'c', default_options : ['buildtype=minsize'])
git = '../../target/unix/' + host_machine.cpu_family() + '/src/git-0.99/'
compat = meson.current_source_dir() / 'git/compat.h'
zlib = dependency('zlib', method : 'pkg-config', static : true)
objects = []
foreach name : ['init-db','hash-object','cat-file','update-cache','write-tree']
  objects += static_library(name,git+name+'.c',dependencies:zlib,
    c_args:['-include',compat,'-DSHA1_HEADER="mozilla-sha1/sha1.h"','-Dmain=git_'+name.replace('-','_')])
endforeach
sources = ['git/main.c']
foreach name : ['read-cache','sha1_file','usage','index','path','patch-delta','gitenv','mozilla-sha1/sha1']
  sources += git+name+'.c'
endforeach
executable('git',sources,dependencies:zlib,link_with:objects,
  c_args:['-include',compat,'-DSHA1_HEADER="mozilla-sha1/sha1.h"'],link_args:['-Wl,-s','-lc','-lqt_c','-lpthread'])
executable('unixcheck','unixcheck.c',link_args:['-Wl,-s'])
