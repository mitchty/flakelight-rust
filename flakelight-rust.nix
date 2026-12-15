# Trying to DRY my WET nix code and yeet flake-utils out of my life.
#
# Note this is VERY opinionated. So unless you like doing things the "mitchty"
# way be sure you want to follow my lead or not.
{
  lib,
  src,
  config,
  flakelight,
  ...
}:
let
  inherit (builtins) fromTOML pathExists readFile;
  inherit (lib)
    mkDefault
    mkIf
    mkMerge
    mkOption
    ;
  inherit (lib.fileset) fileFilter toSource unions;
  inherit (flakelight.types) fileset;

  hasCargoToml = pathExists (src + /Cargo.toml);

  cargoToml = if hasCargoToml then fromTOML (readFile (src + /Cargo.toml)) else { };
  tomlPackage = cargoToml.package or cargoToml.workspace.package or { };
in
{
  options = {
    fileset = mkOption {
      type = fileset;
      default = unions [
        (fileFilter (file: file.hasExt "rs" || file.name == "Cargo.toml") src)
        (src + /Cargo.lock)
      ];
    };

    # Here for cross compilation for windows for matching target variants. Other
    # targets just get the same fenix rust-std target added to the native
    # toolchain.
    crossSystems = mkOption {
      type = lib.types.attrsOf lib.types.attrs;
      default = {
        "x86_64-pc-windows-gnu" = {
          config = "x86_64-w64-mingw32";
          libc = "msvcrt";
        };
      };
    };

    cargoDenyPackage = mkOption {
      type = lib.types.functionTo lib.types.package;
      default = { pkgs, ... }: pkgs.cargo-deny-0_19;
      description = "Cargo deny package derivation";
    };

    # Optionally run cargo audit in `nix flake check`
    audit = {
      enable = mkOption {
        type = lib.types.bool;
        default = false;
        description = "Optionally add a `checks.\"\${pname}-audit\"` entry that runs `cargo audit` against the `advisory-db` input.";
      };
    };

    # Way to splice in other binary crate derivations. Each entry produces a
    # package derivation per defined variant.
    binaries = mkOption {
      default = { };
      description = "Additional cargo binaries to build, with one or more build `variant` types.";
      type = lib.types.attrsOf (
        lib.types.submodule (
          { name, ... }:
          {
            options = {
              crate = mkOption {
                type = lib.types.nullOr lib.types.path;
                default = null;
                description = ''
                  Path to the rust crate binary source directory. Use with `pathDeps` to autocompute a fileset covering the binary and the workspace crates it specifically needs, instead of the entire workspace. Default of `null` uses the whole workspace `fileset`.
                '';
              };

              pathDeps = mkOption {
                type = lib.types.listOf lib.types.path;
                default = [ ];
                description = "Extra workspace crate directories this target depends on.";
              };

              fileset = mkOption {
                type = lib.types.nullOr fileset;
                default = null;
                description = "Explicit fileset to override the default `crate`/`pathDeps` setup if given";
              };

              cargoExtraArgs = mkOption {
                type = lib.types.str;
                default = "-p ${name}";
                description = "Extra `cargo` args for this target. Variants append to this prefix with `extraCargoExtraArgs`.";
              };

              nativeBuildInputs = mkOption {
                type = lib.types.functionTo (lib.types.listOf lib.types.package);
                default = _: [ ];
                description = "Extra native build package derivations to use for all variants.";
              };

              buildInputs = mkOption {
                type = lib.types.functionTo (lib.types.listOf lib.types.package);
                default = _: [ ];
                description = "Extra build package derivations to use for all variants.";
              };

              env = mkOption {
                type = lib.types.functionTo lib.types.attrs;
                default = _: { };
                description = ''
                  Extra env vars to apply to all variants.
                '';
              };

              overrideCraneArgs = mkOption {
                type = lib.types.functionTo lib.types.attrs;
                default = { commonArgs, ... }: commonArgs;
                description = ''
                  Escape hatch function to help return the final crane `commonArgs`. Can be overriden per-variant. Allows changing args directly if needed.
                '';
              };

              extraCraneArgs = mkOption {
                type = lib.types.functionTo lib.types.attrs;
                default = _: { };
                description = ''
                  Extra crane args merged via `//` on top of the final `commonArgs`, after `overrideCraneArgs` has run. Behaves more like you'd expect a nix Arg attrset.
                '';
              };

              postProcess = mkOption {
                type = lib.types.functionTo lib.types.package;
                default = { package, ... }: package;
                description = ''
                  Terminal function applied at the end to handle wrapping of things like env vars or asset paths. Can be overridden per-variant.
                '';
              };

              variants = mkOption {
                default = {
                  default = { };
                };
                description = ''
                  Named build variants of this derivation. The `default` variant produces `packages.<name>`, other names produce `packages.NAME-VARIANT`.
                '';
                type = lib.types.attrsOf (
                  lib.types.submodule {
                    options = {
                      systems = mkOption {
                        type = lib.types.nullOr (lib.types.listOf lib.types.str);
                        default = null;
                        description = "Restrict variant to specific systems. `null` means all systems.";
                      };

                      target = mkOption {
                        type = lib.types.nullOr lib.types.str;
                        default = null;
                        description = "Rust target triple for this variant, or `null` for native.";
                      };

                      pkgs = mkOption {
                        type = lib.types.functionTo lib.types.attrs;
                        default = { pkgs, ... }: pkgs;
                        description = ''
                          Function to return a final package set to build variant with. Here for things like enabling cudaSupport true within the package set. Defaults to identity.
                        '';
                      };

                      craneLib = mkOption {
                        type = lib.types.nullOr (lib.types.functionTo lib.types.attrs);
                        default = null;
                        description = ''
                          Specify the `craneLib` to use for this variant derivation build. Likely unneeded unless you need to do something hokey af like build for an embedded target. Could also be used to have a variant target a nightly toolchain instead too I suppose. You do you bra.

                          Used internally for esp32c3 development to swap out the default fenix cranelib with a rust derivation that can cross compile to the riscv esp32 target. Callers are responsible for owning the toolchain pins/fetches in their own flakes just like the `wasm.bindgencli` "not my problem sounds like a you problem" variable. You own it you bought it, I assume you know what you're doing with this variable.
                        '';
                      };

                      cargoProfile = mkOption {
                        type = lib.types.nullOr lib.types.str;
                        default = null;
                        description = ''
                          Cargo profile name to build with, set via `CARGO_PROFILE`. When missing defaults to the dev profile.
                        '';
                      };

                      rustflags = mkOption {
                        type = lib.types.nullOr lib.types.str;
                        default = null;
                        description = ''
                          Set via the `RUSTFLAGS` env var. Note cargo gives `RUSTFLAGS` top priority over `CARGO_BUILD_RUSTFLAGS` or `build.rustflags`. Future mitch if you combine this with `portable = true` in the same variant, this will replace the static link flags. Don't set both on the same variant unless you also update `rustflags` values with the needed static-linking flags too. This is how past mitch reminds you.
                        '';
                      };

                      extraCargoExtraArgs = mkOption {
                        type = lib.types.str;
                        default = "";
                        description = "Extra args appended to the parent binary derivations `cargoExtraArgs`, ex: `--features foo/bar` etc.";
                      };

                      env = mkOption {
                        type = lib.types.functionTo lib.types.attrs;
                        default = _: { };
                        description = "Merged over the parent derivations `env`.";
                      };

                      nativeBuildInputs = mkOption {
                        type = lib.types.functionTo (lib.types.listOf lib.types.package);
                        default = _: [ ];
                        description = "Native build inputs appended to the derivations `nativeBuildInputs`.";
                      };

                      buildInputs = mkOption {
                        type = lib.types.functionTo (lib.types.listOf lib.types.package);
                        default = _: [ ];
                        description = "Build inputs appended to the derivations `buildInputs`.";
                      };

                      overrideCraneArgs = mkOption {
                        type = lib.types.nullOr (lib.types.functionTo lib.types.attrs);
                        default = null;
                        description = ''
                          Overrides the parent binary's `overrideCraneArgs` entirely if set, not merged or additive.
                        '';
                      };

                      extraCraneArgs = mkOption {
                        type = lib.types.functionTo lib.types.attrs;
                        default = _: { };
                        description = "Extra additive crane attr args merged via `//` on top of the parent binaries `extraCraneArgs` result, applied after `overrideCraneArgs`.";
                      };

                      postProcess = mkOption {
                        type = lib.types.nullOr (lib.types.functionTo lib.types.package);
                        default = null;
                        description = "Allows user to override the derivations `postProcess` setup.";
                      };

                      portable = mkOption {
                        type = lib.types.either lib.types.bool (lib.types.functionTo lib.types.bool);
                        default = false;
                        description = ''
                          Only useful if true and when `target == null` aka on a native platform build.

                          Can either be a bool or a function `{ pkgs, lib, system }: bool` evaluated per system with the host `pkgs` attr set, so that a variant can be portable on specific platforms, ex: `portable = { pkgs, ... }: pkgs.stdenv.hostPlatform.isDarwin;` for a release that is static on macOS only. This is mostly to allow for app bundles that have no /nix/store/ links on macos but let the linux derivations build outside of musl libc.

                          On Linux setup to build a fully static, not static-pie elf binary `<hostArch>-unknown-linux-musl` targets with `CARGO_BUILD_RUSTFLAGS = "-C target-feature=+crt-static -C link-arg=-static -C relocation-model=static"`.

                          On macOS, resets `pkgs` with `crossSystem = pkgs.stdenv.hostPlatform` and will rewrite the libiconv link to /usr. Only that link though so if anything else is linked to /nix/store it'll trip the ensure check. Note that if you link libraries in the /nix/store nothing prevents this binary from not being portable. You break it you buy it, not this guy.

                          Nop with `target` set. Implies `doCheck = false` as tests tend not to cross compile well.

                          Note when true, `ensurePortable` which is on by default actually checks the resulting binaries live up to that promise, and kills the build if they don't, instead of just trusting the build flags did their job.
                        '';
                      };

                      ensurePortable = mkOption {
                        type = lib.types.bool;
                        default = true;
                        description = ''
                          Only meaningful when `portable = true`. After the binary is built, we verify the resulting `$out/bin/*` binary is truly portable and more importantly, if not, fails the build in `postFixup` if it is not. This ensure is: I wasn't asking, to be sure that I don't accidentally break the portable binary builds.

                          - For Linux every binary must have no ELF dynamic section at all, ex: `readelf -l` shows no INTERP or DYNAMIC elf sections present on the binary.
                          - For macOS every binary must have zero linked libraries that point to `/nix/store` checked via `otool -L`, so I don't accidentally depend on libs in /nix/store. Note this only checks linked libraries, not other portability caveats like macOS version shenanigans, codesigning, thats still on you dude.

                          Set to `false` to skip this check entirely if you know better than readelf or otool.
                        '';
                      };

                      wasm = {
                        enable = mkOption {
                          type = lib.types.bool;
                          default = false;
                          description = "Run the variant build through `wasm-bindgen` and optionally `wasm-opt`.";
                        };

                        bindgenCli = mkOption {
                          type = lib.types.functionTo lib.types.package;
                          default =
                            _:
                            throw "flakelight-rust: `binaries.NAME.variants.VARIANT.wasm.bindgenCli` must be provided when `wasm.enable = true`.";
                          description = "Bindgen cli package derivation, required to be provided.";
                        };

                        wasmOptEnable = mkOption {
                          type = lib.types.bool;
                          default = true;
                        };

                        # TODO: probably want to make wasm options to be appendable but this is already gihugic.
                        wasmOptArgs = mkOption {
                          type = lib.types.listOf lib.types.str;
                          default = [
                            "-Oz"
                            "--enable-bulk-memory"
                            "--enable-mutable-globals"
                            "--enable-nontrapping-float-to-int"
                            "--enable-sign-ext"
                          ];
                        };
                      };

                      macosApp = {
                        enable = mkOption {
                          type = lib.types.bool;
                          default = false;
                          description = ''
                            When enabled, bundle a macos .app bundle built from the same variants binary. When enabled creates another derivation with -app appended as the name. The full app bundle ends up in `$out/Applications/NAME.app` with ad-hoc binary signing via `rcodesign`, and the binary is symlinked to `$out/bin` so that `nix run` works the same as the non -app derivation. Only exists on darwin systems, elsewhere this is a nop and no `-app` package is output. Mutually exclusive with `wasm.enable` don't do both in one variant. It never woulda worked anyway.
                          '';
                        };

                        name = mkOption {
                          type = lib.types.nullOr lib.types.str;
                          default = null;
                          description = "App bundle name, applies to the app name as `NAME.app` and the `CFBundleName` in the appplist. Defaults to the binary name.";
                        };

                        executable = mkOption {
                          type = lib.types.nullOr lib.types.str;
                          default = null;
                          description = "Name of the binary in `bin/` that the bundle launches, `CFBundleExecutable`. Defaults to `binaries.NAME`.";
                        };

                        identifier = mkOption {
                          type = lib.types.nullOr lib.types.str;
                          default = null;
                          description = "`CFBundleIdentifier`, reverse dns style. Defaults to `local.<executable>`, set to something relevant.";
                        };

                        version = mkOption {
                          type = lib.types.nullOr lib.types.str;
                          default = null;
                          description = "`CFBundleVersion` and `CFBundleShortVersionString`. Defaults to the crate version.";
                        };

                        minimumSystemVersion = mkOption {
                          type = lib.types.str;
                          default = "11.0";
                          description = "`LSMinimumSystemVersion`.";
                        };

                        icon = mkOption {
                          type = lib.types.nullOr lib.types.path;
                          default = null;
                          description = ''
                            App icon. `.icns` files are copied as-is, anything else is assumed to be a png file for now and converted with `png2icns` from `libicns`. That tool only accepts squares of the sizes the icns format knows about: 16, 32, 48, 128, 256, 512 or 1024 pixels. So... don't send non square png's to this.
                          '';
                        };

                        resources = mkOption {
                          type = lib.types.nullOr lib.types.path;
                          default = null;
                          description = ''
                            Directory contents from here are copied into the final app derivation's `Contents/Resources`.
                          '';
                        };

                        plist = mkOption {
                          type = lib.types.attrs;
                          default = { };
                          description = "Extra `Info.plist` keys merged over the defaults, so you can override any of them if you want.";
                        };

                        sign = mkOption {
                          type = lib.types.bool;
                          default = true;
                          description = "Ad-hoc sign the final bundle with `rcodesign`. Apple silicon refuses to run unsigned code, so turn this off to sign the bundle yourself later if you want to use apple signing.";
                        };
                      };

                      meta = mkOption {
                        type = lib.types.attrs;
                        default = { };
                        description = "Meta attrs merged over the `defaultMeta` derivation for this variant.";
                      };
                    };
                  }
                );
              };
            };
          }
        )
      );
    };

    # They aren't *RUN* here, that happens in `apps.NAME-bench` outside of the
    # nix build sandbox. So they are run closer to what you'd get if you ran
    # cargo bench directly.
    #
    # Each entry gives:
    # - `checks.NAME-bench-compile`: compile only, deps cached per benchmark.
    # - `apps.NAME-bench`: run + record a json results file.
    # - `apps.NAME-bench-compare` / `apps.NAME-bench-check`: compare recorded
    #   runs (check exits 1 on a regression).
    # - `apps.NAME-profile`: samply/flamegraph a bench executable.
    benchmarks = mkOption {
      default = { };
      description = "Criterion`cargo bench` benchmark derivations, `checks.NAME-bench-compile` and `apps.NAME-bench` pairs, plus compare/check/profile apps.";
      type = lib.types.attrsOf (
        lib.types.submodule (
          { name, ... }:
          {
            options = {
              cargoExtraArgs = mkOption {
                type = lib.types.str;
                default = "-p ${name}";
                description = "Extra args to pass into cargo for the derivations cargo invocation.";
              };

              regressionThreshold = mkOption {
                type = lib.types.numbers.positive;
                default = 5;
                description = ''
                  Percent a benchmark must get slower before `NAME-bench-check`
                  calls it a regression. The confidence intervals of the two
                  runs also must not overlap so noisy benchmarks don't trip it.
                '';
              };

              resultsDir = mkOption {
                type = lib.types.str;
                default = "bench-results";
                description = ''
                  Where `NAME-bench` records json results, relative to the cargo
                  workspace root (or absolute). Layout is `resultsDir/NAME/MACHINE/*.json`
                  so a ci job can commit them. Machine defaults to
                  os-arch-hostname, override with BENCH_MACHINE.
                '';
              };
            };
          }
        )
      );
    };

    # The `flakelight-rust-bench` package the `benchmarks.NAME` apps exec. The
    # flake of this repo defaults it to its own release build of tools/bench so
    # you only set this to swap in a different build of it.
    benchTool = mkOption {
      type = lib.types.nullOr (lib.types.functionTo lib.types.package);
      default = null;
      description = "Function of `pkgs` returning the `flakelight-rust-bench` package used by the benchmark apps.";
    };

    # Workspace level inputs and env setup for things like the doc/clippy type
    # derivations which are independent of any binary derivations.
    #
    # This is here mostly if you need to add in something like libssl et al and
    # cargo doc needs that to build/link/compile to actually give you doc
    # outputs. Largely mimics how the binary setups work.
    nativeBuildInputs = mkOption {
      type = lib.types.functionTo (lib.types.listOf lib.types.package);
      default = _: [ ];
      description = "Extra nativeBuildInputs for workspace `package` and `checks` outputs.";
    };

    buildInputs = mkOption {
      type = lib.types.functionTo (lib.types.listOf lib.types.package);
      default = _: [ ];
      description = "Extra buildInputs for workspace `package` and `checks` outputs.";
    };

    env = mkOption {
      type = lib.types.functionTo lib.types.attrs;
      default = _: { };
      description = "Extra env vars for workspace `package` and `checks` outputs.";
    };

    # Simple way to change what .#default is, meant to make it easy to point to
    # one of the binary variant derivations versus pointing at the default
    # workspace derivation which may not be what you want.
    defaultBinary = mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Name of a `binaries.<name>` entry whose default variant becomes `packages.default`, instead of the generic whole-workspace `package`.";
    };
  };

  config = mkMerge [
    (mkIf hasCargoToml {
      # Expose the flake's `craneLib` native `rustToolchain` derivations as nix pkg attributes.
      #
      # This is to allow flakelight to use packages by name directly in say
      # devShell.packages cause lazy.
      withOverlays = [
        config.inputs.fenix.overlays.default
        (final: prev: {
          # Rust toolchain to have applied to the overlay. Used to be
          # config.inputs.fenix.packages.${prev.system}.stable.withComponents
          # but need to have the esp32 stuff work off of the nightly compiler
          # and not stable. This is a for the future thing.
          rustToolchain = prev.fenix.stable.withComponents [
            "cargo"
            "clippy"
            "llvm-tools"
            "rustc"
            "rust-src"
            "rustfmt"
          ];
          craneLib = (config.inputs.crane.mkLib prev).overrideToolchain (_: final.rustToolchain);
        })
      ];

      description = mkIf (tomlPackage ? description) tomlPackage.description;
      license = mkIf (tomlPackage ? license) (mkDefault tomlPackage.license);
      pname = tomlPackage.name or (mkDefault "cargo-workspace");

      treefmtConfig.programs.taplo.enable = true;

      # Default native derivation, with dependency-only artifacts split out into
      # `cargoArtifacts` so that rebuilding your the crates code doesn't require
      # rebuilding every cargo dep needlessly/incessantly. Kinda the whole
      # reason for this chungus, I hate rebuilding deps constantly.

      # NB: The .#default package only gets setup when the user hasn't set one
      # explicitly. The whole idea here is "make things possible but make people
      # be explicit about what they are asking for". Not trying to be "too" cute
      # with this all.
      package = mkIf (config.defaultBinary == null) (
        {
          craneLib,
          defaultMeta,
          pkgs,
          lib,
          system,
        }:
        let
          injected = {
            inherit
              pkgs
              lib
              system
              craneLib
              ;
          };
          resolvedNativeBuildInputs = config.nativeBuildInputs injected;
          resolvedBuildInputs = config.buildInputs injected;
          # Here to let `env` et al to work with things like LD_LIBRARY_PATH and
          # other interpolation and merging. Same crap that `binaries.NAME.env` does.
          # TODO: Future mitch, WET vs DRY? For now its fine it works I have
          # other things to do.
          resolvedInjected = injected // {
            nativeBuildInputs = resolvedNativeBuildInputs;
            buildInputs = resolvedBuildInputs;
          };
          commonArgs = {
            src = toSource {
              root = src;
              inherit (config) fileset;
            };
            # Fallback package name if it can't be found.
            inherit (config) pname;
            version = tomlPackage.version or "0.0.0";
            strictDeps = true;
            nativeBuildInputs = resolvedNativeBuildInputs;
            buildInputs = resolvedBuildInputs;
            # Default to the dev profile, `config.env` will still force a
            # different `CARGO_PROFILE` if specified. Release builds are what
            # the `binaries.<name>.variants` derivations are for. Differing from
            # upstream crane here to match cargo intentionally. Mostly to ensure
            # that all the clippy/nextest/etc.. builds share the same dep
            # derivation. I feel like binaries should be their own separate
            # derivations. This flake is intended to help out develpoers and
            # they should be able to see that if they want an optimized binary
            # that the whole variant thing exists just for that purpose. And you
            # can even setup disparate profiles to do different binaries if you
            # like.
            env = {
              CARGO_PROFILE = "dev";
            }
            // config.env resolvedInjected;
          };
          cargoArtifacts = craneLib.buildDepsOnly commonArgs;
        in
        craneLib.buildPackage (
          commonArgs
          // {
            inherit cargoArtifacts;
            meta = defaultMeta;
          }
        )
      );

      checks =
        {
          craneLib,
          pkgs,
          lib,
          system,
          ...
        }:
        let
          injected = {
            inherit
              pkgs
              lib
              system
              craneLib
              ;
          };
          resolvedNativeBuildInputs = config.nativeBuildInputs injected;
          resolvedBuildInputs = config.buildInputs injected;
          resolvedInjected = injected // {
            nativeBuildInputs = resolvedNativeBuildInputs;
            buildInputs = resolvedBuildInputs;
          };
          commonArgs = {
            src = toSource {
              root = src;
              inherit (config) fileset;
            };
            inherit (config) pname;
            version = tomlPackage.version or "0.0.0";
            strictDeps = true;
            nativeBuildInputs = resolvedNativeBuildInputs;
            buildInputs = resolvedBuildInputs;
            # default package now is the dev cargo profile to share this across check derivations.
            env = {
              CARGO_PROFILE = "dev";
            }
            // config.env resolvedInjected;
          };
          cargoArtifacts = craneLib.buildDepsOnly commonArgs;
        in
        {
          # Ignore non determinism from nix checks, mostly nextest for `nix build --rebuild`'s
          "${config.pname}-clippy" = craneLib.cargoClippy (
            commonArgs
            // {
              inherit cargoArtifacts;
              doInstallCargoArtifacts = false;
              cargoClippyExtraArgs = "--all-targets -- --deny warnings";
            }
          );

          "${config.pname}-doc" = craneLib.cargoDoc (
            commonArgs
            // {
              inherit cargoArtifacts;
              doInstallCargoArtifacts = false;
              env = commonArgs.env // {
                RUSTDOCFLAGS = "--deny warnings";
              };
            }
          );

          "${config.pname}-nextest" = craneLib.cargoNextest (
            commonArgs
            // {
              inherit cargoArtifacts;
              doInstallCargoArtifacts = false;
              partitions = 1;
              partitionType = "count";
            }
          );

          # Setup cargo-deny so that licenses, bans, and source urls are
          # validated by default.
          "${config.pname}-deny" = craneLib.cargoDeny { inherit (commonArgs) src; };
        }
        // lib.optionalAttrs config.audit.enable {
          # User provides the advisory-db as an input, then we use that for
          # checks.
          #
          # This lets things be tested out like so in ci:
          # nix flake check -L --override-input advisory-db github:rustsec/advisory-db
          "${config.pname}-audit" = craneLib.cargoAudit {
            inherit (commonArgs) src;
            advisory-db = config.inputs.advisory-db;
          };
        }
        // (
          # Map every bench derivation into a package derivation and apps
          # derivation for running outside of the nix sandbox. Note, the package
          # derivation doesn't run things intentionally.
          #
          # `cargo bench` uses the bench profile (inherits release) so the
          # dev profile `cargoArtifacts` above can never be reused, every dep
          # would be recompiled on each source change. So each benchmark gets
          # its own bench profile deps derivation built from the dummy source
          # with the exact same cargo args, that way `-p` feature unification
          # matches and the artifacts are actually reused.
          lib.mapAttrs' (
            name: bench:
            let
              benchArtifacts = craneLib.buildDepsOnly (
                commonArgs
                // {
                  pname = "${config.pname}-bench-${name}";
                  env = commonArgs.env // {
                    CARGO_PROFILE = "bench";
                  };
                  buildPhaseCargoCommand = "cargo bench ${bench.cargoExtraArgs} --no-run --locked";
                  doCheck = false;
                }
              );
            in
            lib.nameValuePair "${name}-bench-compile" (
              craneLib.mkCargoDerivation (
                commonArgs
                // {
                  cargoArtifacts = benchArtifacts;
                  pnameSuffix = "-bench-compile-${name}";
                  buildPhaseCargoCommand = "";
                  checkPhaseCargoCommand = "cargo bench ${bench.cargoExtraArgs} --no-run";
                  doCheck = true;
                }
              )
            )
          ) config.benchmarks
        );

      # Extra flake outputs: cargo-deny, dotdeps, and one derivation per
      # `binaries.<name>.variants.<variant>` entry (windows cross builds
      # included - just a variant with `target = "x86_64-pc-windows-gnu"`,
      # see `crossSystems`/`mkCrossPkgsFor` below).
      packages =
        { system, ... }:
        let
          mkCrossPkgsFor =
            target:
            import config.inputs.nixpkgs {
              inherit system;
              crossSystem = config.crossSystems.${target};
            };

          # Reuse the `craneLib` or `rustToolchain` when possible. Mostly for
          # native builds. Only falls back the chonky boi fenix stuff mostly for
          # cross compilation tasks.
          mkCraneLibFor =
            target: pkgsFor:
            if target == null && pkgsFor ? craneLib then
              pkgsFor.craneLib
            else
              let
                toolchain =
                  if target == null then
                    config.inputs.fenix.packages.${system}.stable.toolchain
                  else
                    config.inputs.fenix.packages.${system}.combine [
                      config.inputs.fenix.packages.${system}.stable.cargo
                      config.inputs.fenix.packages.${system}.stable.rustc
                      config.inputs.fenix.packages.${system}.targets.${target}.stable.rust-std
                    ];
              in
              (config.inputs.crane.mkLib pkgsFor).overrideToolchain (_: toolchain);

          depsSrc = toSource {
            root = src;
            fileset = unions [
              (src + /Cargo.toml)
              (src + /Cargo.lock)
              (fileFilter (file: file.name == "Cargo.toml" || file.name == "build.rs") src)
            ];
          };

          # Binary version at eval time its Cargo.toml, `version.workspace =
          # true` will fallback to the workspace version if this fails.
          mkCrateVersion =
            binCfg:
            let
              crateToml = binCfg.crate + "/Cargo.toml";
              version =
                if binCfg.crate != null && pathExists crateToml then
                  (fromTOML (readFile crateToml)).package.version or null
                else
                  null;
            in
            if builtins.isString version then version else tomlPackage.version or "0.0.0";

          mkCrateSrc =
            pkgs: craneLib: binName: binCfg:
            if binCfg.fileset != null then
              toSource {
                root = src;
                inherit (binCfg) fileset;
              }
            else if binCfg.crate != null then
              let
                dummyWorkspaceSrc = craneLib.mkDummySrc { inherit src; };
                dirs = [ binCfg.crate ] ++ binCfg.pathDeps;
                realSrc = toSource {
                  root = src;
                  fileset = unions (
                    [
                      (src + /Cargo.toml)
                      (src + /Cargo.lock)
                    ]
                    ++ map craneLib.fileset.commonCargoSources dirs
                  );
                };
              in
              pkgs.runCommand "${binName}-src" { } ''
                mkdir -p $out
                cp --recursive --no-preserve=mode,ownership ${dummyWorkspaceSrc}/. $out/
                chmod -R u+w $out
                cp --recursive --no-preserve=mode,ownership ${realSrc}/. $out/
                chmod -R u+w $out
              ''
            else
              toSource {
                root = src;
                inherit (config) fileset;
              };

          mkWasmOutput =
            {
              pkgs,
              lib,
              wasmCfg,
              wasmPackage,
              wasmFile,
              pname,
            }:
            let
              bindgenCli = wasmCfg.bindgenCli { inherit pkgs lib; };
            in
            pkgs.runCommand "${pname}-wasm-bindgen"
              {
                nativeBuildInputs = [ bindgenCli ] ++ lib.optionals wasmCfg.wasmOptEnable [ pkgs.binaryen ];
              }
              (
                ''
                  mkdir -p $out/wasm
                  ${bindgenCli}/bin/wasm-bindgen \
                    --out-dir $out/wasm \
                    --target web \
                    --no-typescript \
                    ${wasmPackage}/${wasmFile}
                ''
                + lib.optionalString wasmCfg.wasmOptEnable ''
                  for f in $out/wasm/*_bg.wasm; do
                    ${pkgs.binaryen}/bin/wasm-opt ${lib.concatStringsSep " " wasmCfg.wasmOptArgs} -o "$f.opt" "$f"
                    mv "$f.opt" "$f"
                  done
                ''
              );

          # Wrap an already built binary variant to
          # `$out/Applications/NAME.app`. `rcodesign` then signs it and
          # `libicns` is used to turn a png into the icns fle macOS wants for
          # the app icon.
          mkMacosAppOutput =
            {
              pkgs,
              lib,
              appCfg,
              appPackage,
              binName,
              crateVersion,
              pname,
              variantName,
            }:
            let
              exe = if appCfg.executable != null then appCfg.executable else binName;
              bundleName = if appCfg.name != null then appCfg.name else exe;
              version = if appCfg.version != null then appCfg.version else crateVersion;
              hasIcon = appCfg.icon != null;
              iconIsIcns = hasIcon && lib.hasSuffix ".icns" (toString appCfg.icon);
              bundleDir = "$out/Applications/${bundleName}.app";

              infoPlist = pkgs.writeText "${pname}-Info.plist" (
                lib.generators.toPlist { escape = true; } (
                  {
                    CFBundleName = bundleName;
                    CFBundleDisplayName = bundleName;
                    CFBundleExecutable = exe;
                    CFBundleIdentifier = if appCfg.identifier != null then appCfg.identifier else "local.${exe}";
                    CFBundlePackageType = "APPL";
                    CFBundleInfoDictionaryVersion = "6.0";
                    CFBundleShortVersionString = version;
                    CFBundleVersion = version;
                    LSMinimumSystemVersion = appCfg.minimumSystemVersion;
                    NSHighResolutionCapable = true;
                  }
                  // lib.optionalAttrs hasIcon { CFBundleIconFile = "AppIcon"; }
                  // appCfg.plist
                )
              );
            in
            if !pkgs.stdenv.hostPlatform.isDarwin then
              throw "flakelight-rust: `binaries.*.variants.${variantName}.macosApp` bundles can only be built on darwin."
            else
              pkgs.runCommand "${pname}-${version}"
                {
                  nativeBuildInputs = [
                    pkgs.libicns
                    pkgs.rcodesign
                  ];
                  meta = (appPackage.meta or { }) // {
                    mainProgram = exe;
                  };
                }
                ''
                  mkdir -p "${bundleDir}/Contents/MacOS" "${bundleDir}/Contents/Resources" $out/bin

                  # Keep all mode bits on the file copies, `--no-preserve=mode`
                  # would drop the exec bit. Store files are read only so chmod
                  # them later.
                  cp --preserve=mode ${appPackage}/bin/* "${bundleDir}/Contents/MacOS/"
                  if [ ! -x "${bundleDir}/Contents/MacOS/${exe}" ]; then
                    printf '%s\n' "flakelight-rust: no executable '${exe}' in ${appPackage}/bin to launch from the app bundle, set macosApp.executable." >&2
                    exit 1
                  fi

                  cp ${infoPlist} "${bundleDir}/Contents/Info.plist"
                  ${lib.optionalString iconIsIcns ''
                    cp ${appCfg.icon} "${bundleDir}/Contents/Resources/AppIcon.icns"
                  ''}${
                    lib.optionalString (hasIcon && !iconIsIcns) ''
                      png2icns "${bundleDir}/Contents/Resources/AppIcon.icns" ${appCfg.icon}
                    ''
                  }${
                    lib.optionalString (appCfg.resources != null) ''
                      cp --recursive --preserve=mode ${appCfg.resources}/. "${bundleDir}/Contents/Resources/"
                    ''
                  }
                  chmod -R u+w "${bundleDir}"

                  ${lib.optionalString appCfg.sign ''
                    rcodesign sign "${bundleDir}"
                  ''}

                  # So `nix run` and anything on PATH still gets the binary.
                  ln -s "../Applications/${bundleName}.app/Contents/MacOS/${exe}" "$out/bin/${exe}"
                '';

          mkVariantPackage =
            name: binCfg: variantName: rawVariantCfg: asApp:
            {
              pkgs,
              craneLib,
              defaultMeta,
              ...
            }:
            let
              # Uses the host flakes `pkgs` before merging, every use below is simply a bool.
              variantCfg = rawVariantCfg // {
                portable =
                  if lib.isFunction rawVariantCfg.portable then
                    rawVariantCfg.portable { inherit pkgs lib system; }
                  else
                    rawVariantCfg.portable;
              };

              # `portable` only matters for native builds.
              effectiveTarget =
                if variantCfg.target != null then
                  variantCfg.target
                else if variantCfg.portable && pkgs.stdenv.hostPlatform.isLinux then
                  "${pkgs.stdenv.hostPlatform.parsed.cpu.name}-unknown-linux-musl"
                else
                  null;

              basePkgs =
                if variantCfg.target != null && config.crossSystems ? ${variantCfg.target} then
                  mkCrossPkgsFor variantCfg.target
                else if variantCfg.portable && pkgs.stdenv.hostPlatform.isLinux then
                  # Static musl build for the host arch: not a fixed triple
                  # in `crossSystems` since it depends on the current arch.
                  #
                  # TODO: Cross compiling a static aarch64 setup in future maybe.
                  import config.inputs.nixpkgs {
                    inherit system;
                    crossSystem.config = effectiveTarget;
                  }
                else if variantCfg.portable && pkgs.stdenv.hostPlatform.isDarwin then
                  # Self-cross to force nixpkgs into system-library-only
                  # linking mode for macos cli type binaries.
                  import config.inputs.nixpkgs {
                    inherit system;
                    crossSystem = pkgs.stdenv.hostPlatform;
                  }
                else
                  pkgs;

              pkgsFor = variantCfg.pkgs {
                inherit lib system;
                target = effectiveTarget;
                pkgs = basePkgs;
              };

              craneLibFor =
                if variantCfg.craneLib != null then
                  variantCfg.craneLib {
                    inherit lib system;
                    target = effectiveTarget;
                    pkgs = pkgsFor;
                  }
                else
                  mkCraneLibFor effectiveTarget pkgsFor;

              injected = {
                inherit lib system;
                target = effectiveTarget;
                pkgs = pkgsFor;
                craneLib = craneLibFor;
              };

              resolvedNativeBuildInputs =
                binCfg.nativeBuildInputs injected ++ variantCfg.nativeBuildInputs injected;
              resolvedBuildInputs = binCfg.buildInputs injected ++ variantCfg.buildInputs injected;

              resolvedInjected = injected // {
                nativeBuildInputs = resolvedNativeBuildInputs;
                buildInputs = resolvedBuildInputs;
              };

              # A variant without a set/defined profile will now be the dev
              # profile, like cargo and like the workspace package and checks
              # work in non nix lande. `nix build`/`nix run` of a binary is then
              # the fast(er hopefully) build and release is an explicit variant.
              # A `CARGO_PROFILE` from the `env` options wins if the variant
              # hasn't named a profile itself.
              envProfile =
                ((binCfg.env resolvedInjected) // (variantCfg.env resolvedInjected)).CARGO_PROFILE or null;
              effectiveProfile =
                if variantCfg.cargoProfile != null then
                  variantCfg.cargoProfile
                else if envProfile != null then
                  envProfile
                else
                  "dev";

              resolvedEnv =
                lib.optionalAttrs (variantCfg.portable && pkgs.stdenv.hostPlatform.isLinux) {
                  # Ensure no PT_DYNAMIC or PT_INTERP program headers are
                  # present in the elf binary to know that the binary is truly
                  # portable. Versus a "static-pie" setup which has a DYNAMIC
                  # entry at least.
                  CARGO_BUILD_RUSTFLAGS = "-C target-feature=+crt-static -C link-arg=-static -C relocation-model=static";
                }
                // (binCfg.env resolvedInjected)
                // (variantCfg.env resolvedInjected)
                // {
                  CARGO_PROFILE = effectiveProfile;
                }
                // lib.optionalAttrs (variantCfg.rustflags != null) { RUSTFLAGS = variantCfg.rustflags; };

              resolvedExtraCraneArgs =
                (binCfg.extraCraneArgs resolvedInjected) // (variantCfg.extraCraneArgs resolvedInjected);

              profileDir = if effectiveProfile == "dev" then "debug" else effectiveProfile;

              baseCommonArgs = {
                src = mkCrateSrc pkgs craneLib name binCfg;
                pname = name;
                # Crate src can itself be a derivation, ref: `mkCrateSrc`. Crane
                # reads the version from, and vendors from, `src` when not told
                # otherwise. Doing that on a derivation is a nix IFD so give it
                # both bits of data from the plain source tree derivation to
                # avoid the IFD call which is not really needed nor wanted for
                # infra style nix.
                version = mkCrateVersion binCfg;
                cargoVendorDir = craneLibFor.vendorCargoDeps { src = depsSrc; };
                strictDeps = true;
                cargoExtraArgs = lib.concatStringsSep " " (
                  lib.filter (s: s != "") [
                    binCfg.cargoExtraArgs
                    variantCfg.extraCargoExtraArgs
                  ]
                );
                nativeBuildInputs = resolvedNativeBuildInputs;
                buildInputs = resolvedBuildInputs;
                env = resolvedEnv;
              }
              // lib.optionalAttrs (binCfg.fileset == null && binCfg.crate != null) {
                # Newer crane reads the crate description for `meta` from `src`
                # even when pname/version are set, and `src` is a derivation in
                # this case so that is an IFD. Point it at the plain source.
                cargoToml = binCfg.crate + "/Cargo.toml";
              }
              // lib.optionalAttrs (effectiveTarget != null || variantCfg.portable) {
                # Cross compiled wasm, static, or portableish stuff can't really
                # check unit tests so don't even try.
                doCheck = false;
              }
              // lib.optionalAttrs (effectiveTarget != null) {
                CARGO_BUILD_TARGET = effectiveTarget;
              };

              overrideCraneArgsFn =
                if variantCfg.overrideCraneArgs != null then
                  variantCfg.overrideCraneArgs
                else
                  binCfg.overrideCraneArgs;
              postProcessFn =
                if variantCfg.postProcess != null then variantCfg.postProcess else binCfg.postProcess;

              commonArgs =
                (overrideCraneArgsFn (injected // { commonArgs = baseCommonArgs; })) // resolvedExtraCraneArgs;

              # Keep the version directly out of the deps derivation so that a version bump
              # doesn't rebuild every dependency if thats all that changed. Also here for the IFD avoidance.
              cargoArtifacts = craneLibFor.buildDepsOnly (
                commonArgs
                // {
                  src = depsSrc;
                  version = tomlPackage.version or "0.0.0";
                }
              );

              readelf = "${pkgs.buildPackages.binutils}/bin/readelf";
              otool = "${pkgs.buildPackages.cctools}/bin/otool";
              installNameTool = "${pkgs.buildPackages.cctools}/bin/install_name_tool";

              # Abuse a stupid human trick of just patching out the libiconv
              # link that we get from nix builds. Anything beyond that will
              # survive if it links to /nix/store, if anyone wants to static
              # link archives from /nix/store stuff it'll be fine otherwise this
              # will keep most cli binaries working.
              portableDarwinRelinkPostInstall =
                lib.optionalString (variantCfg.portable && pkgsFor.stdenv.hostPlatform.isDarwin)
                  ''
                    for bin in "$out"/bin/*; do
                      [ -f "$bin" ] || continue
                      libiconv_path=$(${otool} -L "$bin" | awk '/libiconv/ && /\/nix\/store/ {print $1; exit}')
                      if [ -n "$libiconv_path" ]; then
                        ${installNameTool} -change "$libiconv_path" /usr/lib/libiconv.2.dylib "$bin"
                      fi
                    done
                  '';

              portableEnsurePostFixup = lib.optionalString (variantCfg.portable && variantCfg.ensurePortable) (
                # TODO: Do I let static-pie executables work too? They do have a
                # DYNAMIC segment for self relocation of functions.... Eh future
                # me problem. Mabye an enum for linux on what kinda static
                # binary gets yeeted to disk.
                if pkgsFor.stdenv.hostPlatform.isLinux then
                  ''
                    for bin in "$out"/bin/*; do
                      [ -f "$bin" ] || continue
                      if ${readelf} -l "$bin" 2>/dev/null | grep -qE 'INTERP|DYNAMIC'; then
                        printf '%s\n' "flakelight-rust: portable binary '$bin' contais ELF INTERP and/or DYNAMIC program headers." >&2
                        ${readelf} -l "$bin" >&2 || true
                        printf '%s\n' "Set binaries.${name}.variants.${variantName}.ensurePortable = false if that's actually expected for this binary." >&2
                        exit 1
                      fi
                    done
                  ''
                else if pkgsFor.stdenv.hostPlatform.isDarwin then
                  ''
                    for bin in "$out"/bin/*; do
                      [ -f "$bin" ] || continue
                      if ${otool} -L "$bin" | tail -n +2 | grep -q '/nix/store'; then
                        printf '%s\n' "flakelight-rust: portable binary '$bin' has dynamic links pointing to /nix/store:" >&2
                        ${otool} -L "$bin" | tail -n +2 | grep '/nix/store' >&2
                        printf '%s\n' "Set binaries.${name}.variants.${variantName}.ensurePortable = false if that's actually expected for this binary." >&2
                        exit 1
                      fi
                    done
                  ''
                else
                  ""
              );

              # The final build derivation args. Used mostly for wasm builds
              # and the `ensurePortable` check now toooo....
              finalArgs =
                commonArgs
                // lib.optionalAttrs variantCfg.wasm.enable {
                  doInstallCargoArtifacts = false;
                  installPhaseCommand = ''
                    runHook preInstall
                    mkdir -p $out
                    cp -r target/${effectiveTarget}/${profileDir} $out/
                    runHook postInstall
                  '';
                }
                // lib.optionalAttrs (portableDarwinRelinkPostInstall != "") {
                  postInstall = (commonArgs.postInstall or "") + portableDarwinRelinkPostInstall;
                }
                // lib.optionalAttrs (portableEnsurePostFixup != "") {
                  postFixup = (commonArgs.postFixup or "") + portableEnsurePostFixup;
                };

              built = craneLibFor.buildPackage (
                finalArgs
                // {
                  inherit cargoArtifacts;
                  meta =
                    defaultMeta
                    // {
                      platforms = [ pkgsFor.stdenv.hostPlatform.system ];
                    }
                    // variantCfg.meta;
                }
              );

              pname = if variantName == "default" then name else "${name}-${variantName}";

              withWasm =
                if variantCfg.wasm.enable then
                  mkWasmOutput {
                    inherit pkgs lib pname;
                    wasmCfg = variantCfg.wasm;
                    wasmPackage = built;
                    wasmFile = "${profileDir}/${name}.wasm";
                  }
                else
                  built;

              variantPackage = postProcessFn (injected // { package = withWasm; });
            in
            if !asApp then
              variantPackage
            else if variantCfg.wasm.enable then
              throw "flakelight-rust: `binaries.${name}.variants.${variantName}` can't enable both `wasm` and `macosApp`."
            else
              # Bundle of the variant binary itsef, so `postProcess` is already
              # applied and is not run a second time on the bundle as it would
              # just waste time.
              mkMacosAppOutput {
                inherit
                  pkgs
                  lib
                  variantName
                  ;
                pname = "${pname}-app";
                appCfg = variantCfg.macosApp;
                appPackage = variantPackage;
                binName = name;
                crateVersion = mkCrateVersion binCfg;
              };

          # Each variant is a package, `macosApp.enable` adds a second `-app`
          # derivation that bundles that variants binary. Like `portable` that
          # is a nop where it doesn't apply, no bundle outside of darwin.
          binaryOutputs = lib.concatMapAttrs (
            name: binCfg:
            lib.concatMapAttrs (
              variantName: variantCfg:
              let
                outName = if variantName == "default" then name else "${name}-${variantName}";
              in
              lib.optionalAttrs (variantCfg.systems == null || lib.elem system variantCfg.systems) (
                {
                  ${outName} = mkVariantPackage name binCfg variantName variantCfg false;
                }
                // lib.optionalAttrs (variantCfg.macosApp.enable && lib.hasSuffix "-darwin" system) {
                  "${outName}-app" = mkVariantPackage name binCfg variantName variantCfg true;
                }
              )
            ) binCfg.variants
          ) config.binaries;
        in
        {
          # cargo deny with -g support for dep graphviz support, have to look
          # into if I need this any longer.
          cargo-deny-0_19 =
            {
              pkgs,
              lib,
              defaultMeta,
              ...
            }:
            pkgs.rustPlatform.buildRustPackage rec {
              pname = "cargo-deny";
              version = "0.19.9";

              src = pkgs.fetchFromGitHub {
                owner = "EmbarkStudios";
                repo = "cargo-deny";
                rev = version;
                hash = "sha256-b3p4UxMDUNMKusgGDji3A0myfAfYU+o4DFnhM4mrWao=";
              };

              cargoHash = "sha256-+FWEA2T8CASg3MmTb7WpN4MO8lwiLZtsVDuWMddkUgA=";

              nativeBuildInputs = [ pkgs.pkg-config ];
              buildInputs = [
                pkgs.zstd
              ]
              ++ lib.optionals pkgs.stdenv.hostPlatform.isDarwin [ pkgs.apple-sdk ];

              env.ZSTD_SYS_USE_PKG_CONFIG = true;

              # Tests require network access so ignore em.
              doCheck = false;

              meta = defaultMeta // {
                description = "Cargo plugin to help you manage large dependency graphs";
                mainProgram = "cargo-deny";
              };
            };

          # Hacky way to abuse cargo-deny's graph output to generate graphviz
          # dot files and render them to pngs for any duplicate/banned
          # dependencies. Pair with `apps.dotdeps` via nix run .#dotdeps to
          # open the resulting dir containing the pngs, if any were generated that is.
          dotdeps =
            {
              pkgs,
              craneLib,
              ...
            }:
            craneLib.mkCargoDerivation {
              src = toSource {
                root = src;
                inherit (config) fileset;
              };
              pname = "dotdeps";

              nativeBuildInputs = [
                pkgs.graphviz
                (config.cargoDenyPackage { inherit pkgs lib; })
              ];

              # crane requires cargoArtifacts but like cargoDeny set this to null.
              cargoArtifacts = null;
              doInstallCargoArtifacts = false;

              buildPhaseCargoCommand = ''
                mkdir -p "$out"
                cargo --offline deny check bans licenses sources
                cargo --offline deny check -g "$out" bans
              '';

              installPhaseCommand = ''
                for f in "$out"/graph_output/*.dot; do
                  [ -e "$f" ] || continue
                  dot -Tpng "$f" -o "$out/graph_output/$(basename "''${f%.dot}").png"
                done
              '';
            };
        }
        // binaryOutputs
        // lib.optionalAttrs (config.defaultBinary != null) {
          default =
            binaryOutputs.${config.defaultBinary} or (throw ''
              flakelight-rust: defaultBinary "${config.defaultBinary}" has no default variant. Check that binaries.${config.defaultBinary}.variants.default exists somewhere.
            '');
        };

      # Note for now this is a batteries included setup. That means profiling
      # targets work with all that bs too for whatever its needed for. I end up
      # tracking down memory resource leaks a lot from rando crates.
      devShell = {
        packages =
          pkgs: with pkgs; [
            rustToolchain
            rust-analyzer
            cargo-edit
            cargo-outdated
            cargo-nextest
            cargo-deny
            cargo-bloat
            cargo-criterion
            # Profiling/benchmarking: samply and flamegraph are what the
            # `NAME-profile` apps use, hyperfine is for timing whole binaries
            # which criterion is bad at, show-asm for "did that inline".
            samply
            cargo-flamegraph
            hyperfine
            cargo-show-asm
            # For `jeprof` call graphs using jemalloc-pprof-style profiling dumps
            ghostscript
          ];

        # Be sure we point at the fenix rust install in the devshell to match
        # what builds in the derivations.
        env =
          { pkgs, ... }:
          {
            # Need to ensure `pkgs.fenix` from the overlay is in use for the
            # devshell not the one off of fenix normally.
            RUST_SRC_PATH = "${pkgs.fenix.stable.rust-src}/lib/rustlib/src/rust/library";
          };
      };

      # Foreach benchmarks.NAME we map to a set of apps. The checks only "just
      # build" the benchmarks, the apps run them outside of the sandbox. All
      # of them exec the flakelight-rust-bench tool (tools/bench in this repo,
      # see `benchTool`) with a json config generated from the options.
      #
      # Everything after `nix run .#APP --` goes to the tool, after the
      # subcommand. For `NAME-bench` and `NAME-profile` args for criterion or
      # the bench executable go after a second `--`.
      #
      # TODO: size recording, ci to commit the results, see the readme.
      apps =
        let
          benchApp =
            pkgs: name: bench:
            {
              suffix,
              subcommand,
              extraInputs ? (_: [ ]),
            }:
            let
              appName = "${name}-${suffix}";
              tool =
                if config.benchTool == null then
                  throw "flakelight-rust: `benchTool` is not set, the benchmark apps have nothing to run. Import flakelight-rust's `flakelightModules.default` or set `benchTool` yourself."
                else
                  config.benchTool pkgs;
              benchConfig = pkgs.writeText "${appName}-config.json" (
                builtins.toJSON {
                  inherit name;
                  cargo_args = bench.cargoExtraArgs;
                  regression_threshold = bench.regressionThreshold;
                  results_dir = bench.resultsDir;
                }
              );
            in
            {
              type = "app";
              program = "${
                pkgs.writeShellApplication {
                  name = appName;
                  # What the tool shells out to: cargo and rustc for the
                  # toolchain, cargo-criterion to run, git for revisions,
                  # uname from coreutils for the machine info.
                  runtimeInputs = [
                    pkgs.rustToolchain
                    pkgs.cargo-criterion
                    pkgs.git
                    pkgs.coreutils
                  ]
                  ++ extraInputs pkgs;
                  # The benchmarking apps need to run cargo outside of the
                  # derivation or at least thats the only sane way I can think
                  # of doing this. So nothing puts libiconv in place for macos
                  # at least. Without this hack ld fails to link iconv into the
                  # final binary when cargo tries to build.
                  #
                  # So we can set LIBRARY_PATH so that the wrapped cc/ld work
                  # without stdenv setup hooks you would normally use in a
                  # derivation.
                  text = ''
                    ${lib.optionalString pkgs.stdenv.hostPlatform.isDarwin ''
                      export LIBRARY_PATH="${lib.makeLibraryPath [ pkgs.libiconv ]}''${LIBRARY_PATH:+:$LIBRARY_PATH}"
                    ''}
                    exec ${lib.getExe' tool "flakelight-rust-bench"} ${subcommand} --config ${benchConfig} "$@"
                  '';
                }
              }/bin/${appName}";
            };
        in
        (lib.concatMapAttrs (
          name: bench:
          lib.mapAttrs'
            (
              suffix: spec:
              lib.nameValuePair "${name}-${suffix}" (
                { pkgs, ... }: benchApp pkgs name bench (spec // { inherit suffix; })
              )
            )
            {
              # Runs the benchmarks and records a results json file.
              bench = {
                subcommand = "run";
              };
              # Compare two recorded runs, previous vs latest by default or
              # `-- --rev REV` to benchmark REV and compare against that.
              bench-compare = {
                subcommand = "compare";
              };
              # Same as compare but exit 1 on regressions, for ci/pre-push.
              bench-check = {
                subcommand = "check";
              };
              # samply (or `-- --flamegraph`) on the bench executable.
              profile = {
                subcommand = "profile";
                extraInputs = pkgs: [
                  pkgs.samply
                  pkgs.cargo-flamegraph
                ];
              };
            }
        ) config.benchmarks)
        // {
          # Opens the cargo-deny duplicate-dep graphs output in a browser/viewer if
          # any were generated, otherwise says so and no-ops out as a non failure.
          #
          # TODO: Should maybe make the default if not in a gui setup to just dump dir?
          dotdeps =
            {
              pkgs,
              ...
            }:
            let
              opener = if pkgs.stdenv.hostPlatform.isDarwin then "open" else "xdg-open";
            in
            {
              type = "app";
              program = "${
                pkgs.writeShellApplication {
                  name = "dotdeps";
                  text = ''
                    dir="${pkgs.dotdeps}/graph_output"
                    if [ -z "$(ls -A "$dir" 2>/dev/null)" ]; then
                      printf "no duplicate cargo deps found in %s, nothing to do.\n" "$dir" >&2
                    else
                      ${opener} "$dir"
                    fi
                  '';
                }
              }/bin/dotdeps";
            };
        };

      # flakelight-mitchty does the nix flake update, this only does the rust/cargo bits.
      updateExtra = [
        (
          { pkgs, ... }:
          pkgs.writeShellApplication {
            name = "update-cargo";
            runtimeInputs = [
              pkgs.cargo
              pkgs.cargo-edit
            ];
            text = ''
              cargo update --verbose
              cargo upgrade --verbose
            '';
          }
        )
      ];
    })
  ];
}
