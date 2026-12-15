# Shows `macosApp`, wrapping a variant into a macOS `.app` bundle.
{
  description = "mitchty/flakelight-rust macos-app bundle example";
  inputs = {
    flakelight.url = "github:nix-community/flakelight";
    flakelight-rust.url = "path:../..";
  };
  outputs =
    {
      self,
      flakelight,
      flakelight-rust,
      ...
    }:
    flakelight ./. (
      { lib, ... }:
      {
        imports = [ flakelight-rust.flakelightModules.default ];
        inputs.self = self;

        systems = [
          "x86_64-linux"
          "aarch64-linux"
          "aarch64-darwin"
        ];

        fileset = lib.fileset.unions [
          (lib.fileset.fileFilter (f: f.hasExt "rs" || f.name == "Cargo.toml") ./.)
          (./. + /Cargo.lock)
          ./deny.toml
        ];

        binaries.appdemo.variants = {
          default = { };

          portable = {
            cargoProfile = "release";
            # Not required for an app, but ensures nothing in the bundle links
            # against /nix/store so it can be copied to another mac. This is
            # more like what a real gui app would be.
            portable = true;
            macosApp = {
              enable = true;
              name = "App Demo";
              identifier = "dev.mitchty.flakelight-rust.appdemo";
              # png gets turned into an icns for you
              icon = ./icon.png;
              resources = ./resources;
            };
          };
        };
      }
    );
}
