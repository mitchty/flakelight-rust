# flakelight-rust: crane + fenix module for flakelight shenanigans
# SPDX-License-Identifier: BlueOak-1.0.0
#
# I needed to start unifying all my rust nix flake shenanigans somewhere so here it is.
#
# Its not perfect but I'm sick of copy/pasting all the weirdness I do for my
# crane builds and cross compilation.
{
  description = "mitchty flakelight module rust builds via crane + fenix and shenanigans";

  outputs =
    {
      self,
      nixpkgs,
      flakelight,
      crane,
      fenix,
      flakelight-treefmt,
      flakelight-mitchty,
      advisory-db,
      ...
    }:
    let
      inherit (nixpkgs) lib;

      treefmtDefaults = {
        imports = [
          flakelight-treefmt.flakelightModules.default
          flakelight-mitchty.flakelightModules.default
        ];
        treefmtConfig.programs.taplo.enable = true;
      };

      # These are the default systems this works on. Flakes that import
      # flakelight-rust.nix as a module need to set `systems` themselves.
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];

      # What `flakelightModules.default` is for the flakes using this.
      #
      # `benchTool` defaults to the tool built from `tools/bench` below, so
      # consumers get the exact same release build of it that this repo checks.
      rustModule =
        { lib, ... }:
        {
          imports = [
            ./flakelight-rust.nix
            treefmtDefaults
          ];
          inputs.crane = lib.mkDefault crane;
          inputs.fenix = lib.mkDefault fenix;
          inputs.advisory-db = lib.mkDefault advisory-db;
          benchTool = lib.mkDefault (
            pkgs: benchFlake.packages.${pkgs.stdenv.hostPlatform.system}.flakelight-rust-bench
          );
        };

      # Dogfooding: tools/bench is built by this very module like any other
      # consumer would, default variant is the release build. Only its package
      # and its own checks are re-exported below. The rest of what this outputs
      # (formatter, git-hooks, devShell...) would just collide with ours.
      benchFlake = flakelight ./tools/bench {
        imports = [ rustModule ];
        inputs.self = self;
        inherit systems;

        # deny.toml has to be in here for the deny check to find it.
        fileset = lib.fileset.unions [
          ./tools/bench/Cargo.toml
          ./tools/bench/Cargo.lock
          ./tools/bench/deny.toml
          ./tools/bench/src
          ./tools/bench/tests
        ];

        # The tests run git against throwaway repos, in the checks.
        nativeBuildInputs = { pkgs, ... }: [ pkgs.git ];

        # No tests in the release build, the nextest check runs them already.
        # Running them again here with plain `cargo test` (threads in one
        # process) only found races nextest's process per test hides.
        binaries.flakelight-rust-bench.variants.default = {
          extraCraneArgs = _: {
            doCheck = false;
          };
        };
      };

      repoFlake = flakelight ./. (
        { lib, ... }:
        {
          imports = [
            flakelight.flakelightModules.extendFlakelight
            treefmtDefaults
          ];
          inputs.self = self;
          nixDir = ./.;

          inherit systems;

          gitHooks.hooks = lib.mkAfter {
            ci = {
              enable = true;
              name = "ci";
              entry = "nix run .#ci --";
              pass_filenames = false;
              stages = [ "pre-push" ];
            };
          };

          flakelightModule = rustModule;

          devShell.packages = pkgs: [
            pkgs.nil
            pkgs.cargo
          ];

          # Needs network so this can't live in `checks` which build sandboxed.
          # simply checks that every example can build/run nix flake check. Meant
          # more for ci but runnable whenever.
          # nix run .#ci
          apps.ci =
            { pkgs, ... }:
            {
              type = "app";
              program = "${
                pkgs.writeShellApplication {
                  name = "ci";
                  runtimeInputs = [
                    pkgs.nix
                    pkgs.git
                  ];
                  text = ''
                    exec ${./scripts/ci-examples.sh} "$@"
                  '';
                }
              }/bin/ci";
            };

          # Here for ci to update example deps to make sure everything still
          # works. Obvs needs network.
          # nix run .#update-examples
          apps.update-examples =
            { pkgs, ... }:
            {
              type = "app";
              program = "${
                pkgs.writeShellApplication {
                  name = "update-examples";
                  runtimeInputs = [
                    pkgs.nix
                    pkgs.git
                    pkgs.cargo
                    pkgs.nix-update
                  ];
                  text = ''
                    exec ${./scripts/update-examples.sh} "$@"
                  '';
                }
              }/bin/update-examples";
            };
        }
      );
    in
    lib.recursiveUpdate repoFlake {
      packages = lib.genAttrs systems (system: {
        inherit (benchFlake.packages.${system}) flakelight-rust-bench;
      });
      checks = lib.genAttrs systems (
        system:
        lib.filterAttrs (name: _: lib.hasPrefix "flakelight-rust-bench-" name) benchFlake.checks.${system}
      );
    };

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs";
    flakelight = {
      url = "github:nix-community/flakelight";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    flakelight-treefmt = {
      url = "github:m15a/flakelight-treefmt";
      inputs.flakelight.follows = "flakelight";
    };
    flakelight-mitchty = {
      url = "github:mitchty/flakelight-mitchty";
      # url = "git+http://git.home.arpa:3000/mitch/flakelight-mitchty.git";
      inputs = {
        flakelight.follows = "flakelight";
        nixpkgs.follows = "nixpkgs";
      };
    };
    crane.url = "github:ipetkov/crane";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    advisory-db = {
      url = "github:rustsec/advisory-db";
      flake = false;
    };
  };
}
