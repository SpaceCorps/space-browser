# Original isolated codec source-budget fixtures

These three generated fixed synthetic images are used **only** by local Rust
tests and the separately signed disposable emulator instrumentation fixture;
none is fetched from the web or included in the production Android APK.

- `synthetic-1180x760.webp`, 11,598 bytes, SHA-256
  `9e1bf878b4080e5febf53cc7f6db3805f45773dd14309f9597b107bd4ed9b60f`.
  Original RGB pattern: per pixel
  `((x//12*3)%256,(y//12*7)%256,((x+y)//24*5)%256)`, encoded using
  Pillow WebP quality 80, optimize enabled.
- `synthetic-over-width.png`, 1281×1 RGB opaque red, 85 bytes,
  SHA-256 `4d5087cc795349c0d4973f421c37bb645a560c1351956d7db98cc19c50078938`.
- `synthetic-over-pixels.png`, 1100×1000 RGB opaque red, 5,709 bytes,
  SHA-256 `cb001004723ea92aa5a814a74c5e102f4f6c4859e5c3573c98bf37d08c27e9e1`.

The PNGs use 8-bit RGB, filter 0 on each row, zlib-compressed pixel rows and
standard IHDR/IDAT/IEND with CRC32 via Python standard library. The fixed bytes
are the actual test inputs; regeneration under different codec versions can
produce different compressed bytes, so do not silently substitute them.


The exact WebP scaled output for the fixed 512×329 straight-alpha RGBA
fixture is 673,792 bytes, SHA-256
`b3b7a5a78c2d094fed66b28bbb6b00be49aa21a9185340cd7c91c93cb5065dc7`.
The actual codec/scale implementation is tested, not a fake generated pixel
buffer. Any platform output deviation must be investigated, not silently
accepted or treated as a security/resource pass.
