# The formula of the tap chiltuipa/tap: brew install chiltuipa/tap/chiltuipa
# A release writes the address, the checksum and the commit (URL, SHA256 and COMMIT here).
class Chiltuipa < Formula
  desc "Music player for your terminal"
  homepage "https://github.com/chiltuipa/chiltuipa"
  url "URL"
  version "VERSION"
  sha256 "SHA256"
  license all_of: [
    "Apache-2.0",
    { "Apache-2.0" => { with: "LLVM-exception" } },
    "BSD-2-Clause",
    "BSD-3-Clause",
    "CC0-1.0",
    "CDLA-Permissive-2.0",
    "ISC",
    "MIT",
    "MPL-2.0",
    "Unicode-3.0",
    "Unlicense",
    "Zlib",
  ]

  depends_on "cmake" => :build
  depends_on "nasm" => :build
  depends_on "pkgconf" => :build
  depends_on "rust" => :build

  on_linux do
    depends_on "llvm" => :build
    depends_on "alsa-lib"
    depends_on "dbus"
    depends_on "jack"
    depends_on "openssl@3"
    depends_on "pipewire"
    depends_on "pulseaudio"
  end

  # DJ_MODELS_RESOURCE

  def install
    ENV["CHILTUIPA_VERSION"] = version.to_s
    ENV["CHILTUIPA_COMMIT"] = "COMMIT"
    ENV["LIBCLANG_PATH"] = formula_opt_lib("llvm") if OS.linux?
    system "cargo", "install", *std_cargo_args(path: "crates/chiltuipa")
    if (dj = resources.find { |r| r.name == "dj-models" })
      dj.stage do
        (pkgshare/"models").install Dir["models/*"]
        (share/"doc/chiltuipa/models-licenses").install Dir["licenses/*"] if Dir.exist?("licenses")
      end
    end
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/chiltuipa --version")

    # Five seconds of a tone, played to a file in a pseudo-terminal and compared sample for sample.
    tone = (0...(44_100 * 5)).flat_map { |i| [(Math.sin(i * 0.0627) * 3000).to_i] * 2 }
    samples = tone.pack("s<*")
    size = samples.bytesize
    header = ["RIFF", size + 36, "WAVE", "fmt ", 16, 1, 2, 44_100, 176_400, 4, 16, "data", size]
    (testpath/"music/Tone").mkpath
    (testpath/"music/Tone/Tone.wav").binwrite(header.pack("a4Va4a4VvvVVvva4V") + samples)
    ENV["CHILPA_DEV"] = "1"
    ENV["TMPDIR"] = testpath
    ENV["TERM"] = "xterm-256color"
    ENV["XDG_CONFIG_HOME"] = testpath/"config"
    ENV["XDG_DATA_HOME"] = testpath/"data"
    ENV["XDG_CACHE_HOME"] = testpath/"cache"

    require "expect"
    require "io/console"
    require "pty"
    command = [bin/"chiltuipa", "--output", "file:capture", "--log", testpath/"log", testpath/"music/Tone/Tone.wav"]
    PTY.spawn(*command.map(&:to_s)) do |screen, keys, pid|
      screen.winsize = [24, 80]
      assert screen.expect("Tone", 60), "the album is not on the screen"
      sleep 2
      keys.write "\r"
      assert screen.expect("0:0", 30), "it does not play"
      sleep 3
      keys.write ":q\r"
      assert screen.expect("\e[?1049l", 15), "it does not leave"
      Process.wait pid
    end
    played = (testpath/"chilpa-capture.raw").binread
    assert_operator played.bytesize, :>, 44_100
    length = [played.bytesize, samples.bytesize].min
    assert_equal samples.byteslice(0, length), played.byteslice(0, length)
  end
end
