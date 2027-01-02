# Spleeter 2-stems licence and attribution

This crate runs the pre-trained 2-stems separation model from
[Spleeter](https://github.com/deezer/spleeter) by Deezer Research (release `v1.4.0`,
`2stems.tar.gz`, SHA-256 `f3a90b39dd2874269e8b05a48a86745df897b848c61f3958efc80a39152bd692`),
converted to fp16 `CSPL` format (`spleeter-2stems-f16.bin`, 39,305,036 bytes, SHA-256
`6def0e6d81b9ac60dee3987112edad06cd5d7b39c338216478ffeee72b57c1f8`) by
`scripts/convert-spleeter.py`.

## Licence status notes

Both published statements about the pre-trained weights are recorded here:

1. In the JOSS paper (*Spleeter: a fast and efficient music source separation tool with
   pre-trained models*, Hennequin et al., 2020, https://doi.org/10.21105/joss.02154),
   Deezer states that Spleeter provides "source code and pre-trained models" under the
   MIT licence.
2. The Spleeter repository's README names only the code under the MIT licence, and user
   questions asking for explicit confirmation of the pre-trained weights licence remain open.

## MIT License (Deezer)

```text
MIT License

Copyright (c) 2019 Deezer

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
