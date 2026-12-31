{
  description = "Desktop settings for Wayland sessions";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      cargoToml = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      dials =
        {
          lib,
          stdenv,
          rustPlatform,
          fetchurl,
          linkFarm,
          pkg-config,
          desktop-file-utils,
          fontconfig,
          freetype,
          libGL,
          libxcrypt,
          libxkbcommon,
          wayland,
        }:
        let
          skiaTag = "0.99.0";
          skiaArchive = "skia-binaries-a25a0fdb7d90429aa2d1-${stdenv.hostPlatform.rust.rustcTarget}-gl-jpegd-jpege-pdf-textlayout-vulkan.tar.gz";
          skiaHashes = {
            x86_64-linux = "sha256-CX5413XJFW3EsHC5zKcAjbq1h1E+yxkkuvTPliDzEZs=";
            aarch64-linux = "sha256-/+Di4iETwO7laZGHlD4kvsi8hbE0ERAhAf7hMqyW9Cs=";
          };
          skiaBinaries = linkFarm "skia-binaries-${skiaTag}" {
            "${skiaTag}/${skiaArchive}" = fetchurl {
              url = "https://github.com/rust-skia/skia-binaries/releases/download/${skiaTag}/${skiaArchive}";
              hash = skiaHashes.${stdenv.hostPlatform.system};
            };
          };
          runtimeLibraryPath = lib.makeLibraryPath [
            fontconfig
            libGL
            libxkbcommon
            wayland
          ];
        in
        rustPlatform.buildRustPackage {
          pname = "dials";
          inherit (cargoToml.package) version;

          src = lib.fileset.toSource {
            root = ./.;
            fileset = lib.fileset.unions [
              ./Cargo.toml
              ./Cargo.lock
              ./build.rs
              ./src
              ./ui
              ./dist
              ./README.md
              ./LICENSE
            ];
          };

          cargoLock = {
            lockFile = ./Cargo.lock;
            outputHashes = {
              "appearance-profiles-0.1.0" = "sha256-vqvfQvAAhoxvV8VO6AkWxLP/LiTtAOUVoojFZZmDUcE=";
              "lmtt-core-0.2.2" = "sha256-Aca9AT6dAS8BC0qdKefE8Uo0vEECpuipWEuAjRFuJQc=";
              "monitor-profiles-0.1.0" = "sha256-+HojonyJO/0ZfRpX1Lz+To6I4jCv+eEmkkRPm/q8EqQ=";
              "slint-kit-0.2.0" = "sha256-DXI+QAVSvbP+sAvQtwPuHStr/LSN3JaPC/fsVOZtbCQ=";
            };
          };

          env.SKIA_BINARIES_URL = "file://${skiaBinaries}/{tag}/skia-binaries-{key}.tar.gz";

          nativeBuildInputs = [ pkg-config ];
          buildInputs = [
            fontconfig
            freetype
            libxcrypt
          ];
          nativeCheckInputs = [ desktop-file-utils ];

          preCheck = ''
            export HOME="$(mktemp -d)"
            desktop-file-validate dist/dials.desktop
          '';

          postInstall = ''
            install -Dm644 dist/dials.desktop $out/share/applications/dials.desktop
            install -Dm644 README.md $out/share/doc/dials/README.md
            install -Dm644 LICENSE $out/share/licenses/dials/LICENSE
          '';

          postFixup = ''
            patchelf --add-rpath ${runtimeLibraryPath} $out/bin/dials
          '';

          passthru = { inherit runtimeLibraryPath; };

          meta = {
            description = "Desktop settings for Wayland sessions: displays, power, users, system, and a hub for other settings tools";
            homepage = "https://github.com/MasonRhodesDev/dials";
            license = lib.licenses.mit;
            sourceProvenance = [
              lib.sourceTypes.fromSource
              lib.sourceTypes.binaryNativeCode
            ];
            mainProgram = "dials";
            platforms = systems;
          };
        };
    in
    {
      overlays.default = final: _prev: {
        dials = final.callPackage dials { };
      };

      packages = forAllSystems (pkgs: {
        dials = pkgs.callPackage dials { };
        default = self.packages.${pkgs.stdenv.hostPlatform.system}.dials;
      });

      checks = forAllSystems (pkgs: {
        dials = self.packages.${pkgs.stdenv.hostPlatform.system}.dials;
      });

      devShells = forAllSystems (
        pkgs:
        let
          package = self.packages.${pkgs.stdenv.hostPlatform.system}.dials;
        in
        {
          default = pkgs.mkShell {
            inputsFrom = [ package ];
            packages = [
              pkgs.cargo-deny
              pkgs.clippy
              pkgs.rustfmt
              pkgs.rust-analyzer
            ];
            env = {
              inherit (package) SKIA_BINARIES_URL;
              LD_LIBRARY_PATH = package.runtimeLibraryPath;
            };
          };
        }
      );

      formatter = forAllSystems (pkgs: pkgs.nixfmt);
    };
}
