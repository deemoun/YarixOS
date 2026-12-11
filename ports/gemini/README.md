# Gemini Commander for YarixOS

This native Qt Widgets port is based on upstream commit
`c0e6440f3d4d2e397ae757edaf7bc7d0984476d7` from
https://github.com/siplasplas/gemini-commander. It uses the early two-panel
implementation. The YarixOS changes add local file copy, rename, per-pane paths,
and dispatch to the guest opener. Later upstream plugin and editor modules are outside
this port. Upstream license files ship under /licenses/gemini.

After preparing the same Qt SDK as FeatherPad, run
`ports/gemini/build.sh aarch64` and `ports/gemini/build.sh x86_64` before
building the guest images.
