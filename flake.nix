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

      nixosModules.${system}.default = { config, lib, pkgs, ... }:
        with lib;
        let
          cfg = config.hochreiner.services.binger;
        in {
          options.hochreiner.services.binger = {
            enable = mkEnableOption "Enables the binger service";
            tv_root = mkOption {
              type = types.path;
              description = "Path to the TV shows directory (one subfolder per show)";
              example = "/raid/media/tv_series";
            };
            port = mkOption {
              type = types.port;
              default = 8097;
              description = "Port binger listens on";
            };
          };

          config = mkIf cfg.enable {
            systemd.services."hochreiner.binger" = {
              description = "binger TV show watcher";
              wantedBy = [ "multi-user.target" ];
              after = [ "network.target" ];
              serviceConfig = let pkg = self.packages.${system}.default;
              in {
                Type = "simple";
                Restart = "on-failure";
                StateDirectory = "binger";
                WorkingDirectory = "${pkg}";
                Environment = [
                  "BINGER_TV_ROOT=${cfg.tv_root}"
                  "BINGER_DB_PATH=/var/lib/binger/binger.db"
                  "BINGER_PORT=${toString cfg.port}"
                  "PATH=${pkgs.ffmpeg}/bin:/run/current-system/sw/bin"
                ];
                ExecStart = "${pkg}/bin/binger";
              };
            };
          };
        };
    };
}
