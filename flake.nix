{
  description = "binger - simple TV show watch tracker";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = { self, nixpkgs, ... }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs { inherit system; };

      devDeps = with pkgs; [
        rustc
        cargo
        clippy
        rustfmt
        gcc
        ffmpeg
        nushell
      ];

      binger-cargo-toml = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      hashes-json = builtins.fromJSON (builtins.readFile ./hashes.json);
      buildInputs = with pkgs; [ rustc cargo gcc ];
      path = builtins.concatStringsSep ":" (builtins.map (input: "${input}/bin") buildInputs);

      binger-deps = derivation {
        inherit system;
        name = "${binger-cargo-toml.package.name}-${hashes-json.nix_hash}-deps";
        builder = "${pkgs.nushell}/bin/nu";
        PATH = path;
        args = [ ./builder.nu "vendor" ./. ];

        outputHashAlgo = "sha256";
        outputHashMode = "recursive";
        outputHash = hashes-json.nix_hash;
      };

      binger-bin = derivation {
        inherit system;
        name = "${binger-cargo-toml.package.name}-v${binger-cargo-toml.package.version}";
        builder = "${pkgs.nushell}/bin/nu";
        PATH = path;
        args = [ ./builder.nu "build" ./. binger-deps "binger" hashes-json.vendor_output ];
      };
    in {
      devShells.${system}.default = builtins.derivation {
        name = "binger-dev";
        inherit system;
        builder = "${pkgs.bash}/bin/bash";
        __structuredAttrs = true;

        shellHook = ''
          export PATH="${pkgs.lib.makeBinPath devDeps}:$PATH"
          exec nu
        '';
      };

      packages.${system} = {
        deps = binger-deps;
        bin = binger-bin;
        default = binger-bin;
      };
    };
}