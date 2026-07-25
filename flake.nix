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
    };
}