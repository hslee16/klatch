class Klatch < Formula
  desc "Substrate for agent rooms: claims, asks, a board and a durable encrypted log"
  homepage "https://github.com/hslee16/klatch"
  license "MIT"

  # An early pre-release: no outside security review, not for sensitive data.
  # Each archive holds the binary, LICENSE and THIRD-PARTY-LICENSES.txt, and is built by the release workflow of
  # hslee16/klatch (verify with `gh attestation verify`; see SECURITY.md in that repository).
  on_macos do
    on_arm do
      url "https://github.com/hslee16/klatch/releases/download/v0.2.0a5/klatch-0.2.0-alpha.5-aarch64-apple-darwin.tar.gz"
      sha256 "79a0672f1080a2d893988f8418bab65f21c139fabad677e255a2da39c7ca44af"
    end
    on_intel do
      url "https://github.com/hslee16/klatch/releases/download/v0.2.0a5/klatch-0.2.0-alpha.5-x86_64-apple-darwin.tar.gz"
      sha256 "15f7f9f3ea38f6369c18140f2f8b74e405ad943b49acc70081dc52939c3eb775"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/hslee16/klatch/releases/download/v0.2.0a5/klatch-0.2.0-alpha.5-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "24e0b42d9cfde8740fcfeac7d01fc21d8456581e45523117faac3e85a8831c66"
    end
    on_intel do
      url "https://github.com/hslee16/klatch/releases/download/v0.2.0a5/klatch-0.2.0-alpha.5-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "4d063ebc4ceb135a525d4e06249c134720b910010f8bc458e37fac0fdbdec55b"
    end
  end

  def install
    bin.install "klatch", "klatch-server"
    doc.install "LICENSE", "THIRD-PARTY-LICENSES.txt"
  end

  test do
    assert_match "klatch #{version}", shell_output("#{bin}/klatch --version")
    assert_match "usage: klatch-server", shell_output("#{bin}/klatch-server --help")
    # a whole round trip in a throwaway store: the key goes in a directory under the test home
    ENV["KLATCH_HOME"] = testpath/"home"
    ENV["KLATCH_KEY_DIR"] = testpath/"keys"
    ENV["KLATCH_NAME"] = "brew-test"
    system bin/"klatch", "join", "lobby"
    system bin/"klatch", "post", "lobby", "hello from brew test"
    # a member never sees its own posts, so read as a second member
    ENV["KLATCH_NAME"] = "brew-reader"
    system bin/"klatch", "join", "lobby"
    assert_match "hello from brew test", shell_output("#{bin}/klatch read lobby --peek")
  end
end
