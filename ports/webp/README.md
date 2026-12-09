Decoder-only port of image-webp 0.2.5 (image-rs, MIT OR Apache-2.0).
The lossless and lossy directories retain the upstream frame decoders, with
slice reads, alloc/core imports, bounded partitions and Huffman groups.
Encoder, animation, std I/O and benchmark code are omitted. The small RIFF
reader and pixel limits live in src/lib.rs.
