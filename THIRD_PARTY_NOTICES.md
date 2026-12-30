# Third-party notices

This app is an unofficial project and is not affiliated with Zalo or VNG.
Zalo's name, trademarks, application assets, and server APIs remain theirs.

## Mobile protocol reference

The mobile login flow was ported from
[`hafphongg/zalo-api`](https://github.com/hafphongg/zalo-api) (commit
`b748efe`), an MIT-licensed reference implementation. The Rust code in this
project is an independent port, modified for the supplied Android APK's request
shape, Android ZAID device identity, password padding, and the app's session
format. Zalo's own APK, native libraries, icons, and other assets are not
redistributed here.

```text
MIT License

Copyright (c) 2026 hafphongg

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Mobile inbox protocol reference

The mobile chat/inbox endpoint sequence, message parsing, and message
decryption approach were ported from
[`hailinhmacduc/ZolaKit-Swift`](https://github.com/hailinhmacduc/ZolaKit-Swift),
an MIT-licensed iOS mobile-protocol reference. The Rust code is an independent
port adapted to this Android app's session and UI. Zalo's own APK, native
libraries, icons, and other assets are not redistributed here.

```text
MIT License

Copyright (c) 2026 hailinhmacduc

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## zalo-proto (historical reference, not linked)

The previous desktop/web implementation is from
[`PhamTriHien/ZaloRust`](https://github.com/PhamTriHien/ZaloRust), tag
`v1.1.18`, crate `zalo-proto`, vendored under `vendor/zalo-proto` with a small
Android TLS-root patch. It is **not a dependency of the current app** and is
not linked into the APK; it is retained only as reference material. Its
upstream MIT licence is retained there.

```text
MIT License

Copyright (c) 2026 PhamTriHien

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Slint

The UI uses Slint 1.18.1 under its GPL-3.0-only option; the full GPL text is in
[`LICENSE`](LICENSE). Slint is also offered by its authors under other licence
terms; see <https://slint.dev/pricing> if a non-GPL build is needed.

## Kotlin interface

The interface in `android/` is not part of the released app yet. Its APK contains AndroidX
libraries with Jetpack Compose, the Kotlin standard library, Kotlin coroutines
and serialization, Guava's `ListenableFuture` and JSpecify, all under
Apache-2.0. Its tests use JUnit 4 (EPL-1.0)
and org.json (public domain). `android/gradlew`,
`android/gradlew.bat` and `android/gradle/wrapper/gradle-wrapper.jar` come from
Gradle 9.9.4 (Apache-2.0).

## Other Rust crates

Other Rust dependencies retain their own licences. `Cargo.lock` records the
exact dependency versions. Run `cargo metadata` or a licence-reporting tool
against that lockfile before distributing a binary.

The Android TLS setup uses `webpki-root-certs` 1.0.12 (CDLA-Permissive-2.0) for
the bundled Mozilla root certificates.
