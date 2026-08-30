export def build [] {
  test
  cargo build
}

export def test [] {
  cargo test
  ^deno test --allow-all tests/frontend/
}

export def nix-build [] {
  ^nix build
}

export def update [] {
  ^cargo update
  ^nix flake update
}

def "nu-complete version-part" [] {
  ["major" "minor" "patch"]
}

# Bumps the package version (Cargo.toml + Cargo.lock), commits, and tags the release.
export def bump-version [
  part: string@"nu-complete version-part"  # "major", "minor", or "patch"
] {
  if $part not-in ["major" "minor" "patch"] {
    error make {msg: "part must be one of: major, minor, patch"}
  }

  let status = (^git status --porcelain Cargo.toml Cargo.lock)
  if ($status | str trim) != "" {
    error make {msg: "Cargo.toml or Cargo.lock has uncommitted changes; commit or stash them first"}
  }

  let current = (open Cargo.toml | get package.version)
  let v = ($current | split row "." | each { into int })

  let new_version = match $part {
    "major" => $"($v.0 + 1).0.0"
    "minor" => $"($v.0).($v.1 + 1).0"
    "patch" => $"($v.0).($v.1).($v.2 + 1)"
  }

  open --raw Cargo.toml
    | str replace $"version = \"($current)\"" $"version = \"($new_version)\""
    | save -f Cargo.toml

  ^cargo check --quiet

  ^git add Cargo.toml Cargo.lock
  ^git commit -m $"chore: bump version to v($new_version)"
  ^git tag $"v($new_version)"

  print $"Bumped version ($current) -> ($new_version), committed, and tagged v($new_version)."
}
