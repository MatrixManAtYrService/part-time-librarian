{
  description = "Browse, edit and share large indexes served from a peer swarm";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";
    rust-overlay.url = "github:oxalica/rust-overlay";
    rust-overlay.inputs.nixpkgs.follows = "nixpkgs";
    # Two things come from it. Its source: Cargo reads it as ../peerquet,
    # where a checkout sits when developing. And its ui/ scripts, built
    # (packages.<system>.ui-js), which the page loads. To build against that
    # checkout, with whatever it has uncommitted:
    #   nix build --override-input peerquet git+file://$PWD/../peerquet
    peerquet = {
      # The branch with what the page needs; back to the default branch once
      # that is merged.
      url = "github:MatrixManAtYrService/peerquet/libtorrent-interop";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.rust-overlay.follows = "rust-overlay";
    };
  };

  outputs = { self, nixpkgs, rust-overlay, peerquet }:
    let
      systems = [ "aarch64-darwin" "x86_64-darwin" "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f (import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
      }));
      # The toolchain rustup users get from rust-toolchain.toml.
      toolchain = pkgs: pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
      # zstd is C: building it for wasm32 needs a clang that targets wasm
      # (Apple's doesn't) and an archiver that writes wasm objects.
      wasmCc = pkgs: {
        CC_wasm32_unknown_unknown = "${pkgs.llvmPackages.clang-unwrapped}/bin/clang";
        AR_wasm32_unknown_unknown = "${pkgs.llvmPackages.bintools-unwrapped}/bin/llvm-ar";
      };
      # Every dev command is `cargo xtask <name>`; these are the same commands
      # under short names.
      commands = pkgs: map
        (name: pkgs.writeShellScriptBin name ''exec cargo xtask ${name} "$@"'')
        [ "dist" "dev" "check" ];
    in
    {
      # The built page (share/ptl/site: static files for any web
      # server) and the `ptl` command.
      packages = forAllSystems (pkgs:
        let
          rustPlatform = pkgs.makeRustPlatform { cargo = toolchain pkgs; rustc = toolchain pkgs; };
          # Where `cargo xtask dist` takes peerquet's ui/ scripts from when
          # PEERQUET_UI names it. The Pages workflow builds this too.
          peerquet-ui = peerquet.packages.${pkgs.stdenv.hostPlatform.system}.ui-js;
        in
        {
          inherit peerquet-ui;
          default = rustPlatform.buildRustPackage ({
            pname = "part-time-librarian";
            version = "0.1.0";
            src = self;
            cargoLock.lockFile = ./Cargo.lock;
            PEERQUET_UI = peerquet-ui;
            # Beside the source, where Cargo.toml's paths point.
            postUnpack = ''
              cp -r ${peerquet} peerquet
              chmod -R u+w peerquet
            '';
            buildPhase = ''
              runHook preBuild
              cargo xtask dist
              cargo build --release --package ptl-cli
              runHook postBuild
            '';
            doCheck = false; # `nix develop -c check` runs the tests
            installPhase = ''
              runHook preInstall
              install -Dm755 target/release/ptl $out/bin/ptl
              mkdir -p $out/share/ptl
              cp -r dist $out/share/ptl/site
              runHook postInstall
            '';
          } // wasmCc pkgs);
        });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell ({
          packages = [ (toolchain pkgs) ] ++ commands pkgs;
          shellHook = ''
            echo "commands: dist | dev <index folder> [pointer file] | check   (each is: cargo xtask <name>)"
          '';
        } // wasmCc pkgs);
      });
    };
}
