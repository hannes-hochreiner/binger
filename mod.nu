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

export def update [] {
  ^cargo update
  ^nix flake update
}
