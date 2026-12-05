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
        deno # JS runtime for frontend testing
        chromium # headless browser for frontend end-to-end tests (driven over CDP)
        curl # hitting the HTTP API in tests
      ];

      binger-cargo-toml = builtins.fromTOML (builtins.readFile ./Cargo.toml);

      binger-bin = pkgs.rustPlatform.buildRustPackage {
        pname = binger-cargo-toml.package.name;
        version = binger-cargo-toml.package.version;
        src = ./.;

        cargoLock = {
          lockFile = ./Cargo.lock;
        };

        # nixpkgs' cargo setup hook forces libsqlite3-sys to use pkg-config
        # (LIBSQLITE3_SYS_USE_PKG_CONFIG=1), ignoring rusqlite's "bundled"
        # feature, so the system sqlite has to be provided.
        nativeBuildInputs = [ pkgs.pkg-config ];
        buildInputs = [ pkgs.sqlite ];

        postInstall = ''
          cp -r static $out/static
        '';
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
            tmdb_api_key_file = mkOption {
              type = types.nullOr types.path;
              default = null;
              description = ''
                Path to a file containing `BINGER_TMDB_API_KEY=<key>` (systemd
                EnvironmentFile format). When set, binger enriches shows with
                TMDB descriptions and caches artwork under the state directory.
              '';
              example = "/run/secrets/binger-tmdb";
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
                  "BINGER_IMAGE_CACHE_DIR=/var/lib/binger/images"
                  "BINGER_PORT=${toString cfg.port}"
                  "PATH=${pkgs.ffmpeg}/bin:/run/current-system/sw/bin"
                ];
                EnvironmentFile =
                  lib.optional (cfg.tmdb_api_key_file != null) cfg.tmdb_api_key_file;
                ExecStart = "${pkg}/bin/binger";
              };
            };
          };
        };
    };
}
