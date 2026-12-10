{
  description = "ユニークリーチを最大化する番組選択問題を RPID で解く";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs = {
        nixpkgs.follows = "nixpkgs";
      };
    };
  };

  outputs = {
    self,
    nixpkgs,
    rust-overlay,
    flake-utils,
  }:
    flake-utils.lib.eachDefaultSystem (
      system: let
        overlays = [(import rust-overlay)];
        pkgs = import nixpkgs {
          inherit system overlays;
        };

        rustToolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
        rustPlatform = pkgs.makeRustPlatform {
          cargo = rustToolchain;
          rustc = rustToolchain;
        };
      in {
        devShells.default = pkgs.mkShell {
          name = "rust";
          nativeBuildInputs = [
            rustToolchain
          ];
          buildInputs = [];
          packages = [];

          RUST_SRC_PATH = "${rustToolchain}/lib/rustlib/src/rust/library";
        };

        packages.default = rustPlatform.buildRustPackage {
          pname = "reach-opt";
          version = "0.1.0";
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;
          nativeBuildInputs = [pkgs.pkg-config];
          buildInputs = [pkgs.zstd];
          meta = {
            description = "ユニークリーチを最大化する番組選択問題を RPID で解く";
            homepage = "https://github.com/espeon011/reach-opt";
            license = pkgs.lib.licenses.mit;
            mainProgram = "reach-opt";
          };
        };
      }
    );
}
