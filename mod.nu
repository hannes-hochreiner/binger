export def build [] {
  test
  cargo build
}

export def test [] {
  cargo test
}

export def nix-build [] {
  ^nix build
}