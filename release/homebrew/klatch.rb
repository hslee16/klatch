class Klatch < Formula
  desc "Substrate for agent rooms: claims, asks, a board and a durable encrypted log"
  homepage "https://github.com/hslee16/klatch"
  license "MIT"

  # An early pre-release: no outside security review, not for sensitive data.
  # Each archive holds the binary, LICENSE and THIRD-PARTY-LICENSES.txt, and is built by the release workflow of
  # hslee16/klatch (verify with `gh attestation verify`; see SECURITY.md in that repository).
  on_macos do
    on_arm do
      url "https://github.com/hslee16/klatch/releases/download/v0.2.0a2/klatch-0.2.0-alpha.2-aarch64-apple-darwin.tar.gz"
      sha256 "569d9ba5105172ae93e0f9cf821414a6de47cee4845e061779416b8324f4aec0"
    end
    on_intel do
      url "https://github.com/hslee16/klatch/releases/download/v0.2.0a2/klatch-0.2.0-alpha.2-x86_64-apple-darwin.tar.gz"
      sha256 "65b833d5f15720988bb0b4bbee41894b684452fb6dbe15d02a39b8106afd1897"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/hslee16/klatch/releases/download/v0.2.0a2/klatch-0.2.0-alpha.2-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "e4ccc096ffdade15ffa4ee513efd930ba8a91cd91525266555dba0c5365a0f65"
    end
    on_intel do
      url "https://github.com/hslee16/klatch/releases/download/v0.2.0a2/klatch-0.2.0-alpha.2-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "ff98d358c235e84c5e62cd7b2d3ab834477041c11c36588bbf074597fcda5214"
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
