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

## Opus

The sound of a voice call is coded with [libopus](https://opus-codec.org), built
from the source in the crate `opusic-sys` 0.7.9 (BSD-3-Clause) and called through
the crate `opus` 0.4.0 (MIT or Apache-2.0, Copyright (c) 2016 Tad Hardesty).

```text
Copyright 2001-2023 Xiph.Org, Skype Limited, Octasic,
                    Jean-Marc Valin, Timothy B. Terriberry,
                    CSIRO, Gregory Maxwell, Mark Borgerding,
                    Erik de Castro Lopo, Mozilla, Amazon

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

- Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

- Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

- Neither the name of Internet Society, IETF or IETF Trust, nor the
names of specific contributors, may be used to endorse or promote
products derived from this software without specific prior written
permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER
OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

Opus is subject to the royalty-free patent licenses which are
specified at:

Xiph.Org Foundation:
https://datatracker.ietf.org/ipr/1524/

Microsoft Corporation:
https://datatracker.ietf.org/ipr/1914/

Broadcom Corporation:
https://datatracker.ietf.org/ipr/1526/
```

## Kotlin interface

The APK contains AndroidX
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
