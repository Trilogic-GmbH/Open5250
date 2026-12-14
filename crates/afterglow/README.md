# afterglow

Rust library for the [Afterglow](https://github.com/Trilogic-GmbH/Open5250) TN5250 document/panel extension (protocol version 1, spec 0.2).

Encodes and decodes `0xAF01` records, runs document send/receive state machines, and validates screen reference maps. No network I/O — works on byte slices so any TN5250 client or server can embed it.

## License

MIT OR Apache-2.0
