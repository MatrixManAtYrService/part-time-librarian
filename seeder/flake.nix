{
  description = "qBittorrent built so that it seeds to browsers (WebTorrent peers)";

  # Stock qBittorrent is built on libtorrent 2.0, which speaks to ordinary
  # BitTorrent peers only. Seeding to a browser takes libtorrent's WebTorrent
  # support, which is in its 2.1 branch and off unless asked for. This builds
  # that libtorrent and a qBittorrent (headless: qbittorrent-nox) on top.
  #
  #   nix run github:<owner>/part-time-librarian?dir=seeder -- --webui-port=8080

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";

  outputs = { self, nixpkgs }:
    let
      systems = [ "aarch64-darwin" "x86_64-darwin" "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (pkgs: rec {
        libtorrent = pkgs.libtorrent-rasterbar.overrideAttrs (old: {
          version = "2.1-webtorrent";
          # The head of RC_2_1 when this was written. libdatachannel, which
          # does the WebRTC, comes with it as a submodule.
          src = pkgs.fetchFromGitHub {
            owner = "arvidn";
            repo = "libtorrent";
            rev = "172aa2eece09ffb243f105b77287ad52d1b7545c";
            fetchSubmodules = true;
            hash = "sha256-620MldHWAobHrXIq2z+TDmun2F40/AFTrfYQOQRsYtc=";
          };
          patches = [ ];
          cmakeFlags = (old.cmakeFlags or [ ]) ++ [ "-Dwebtorrent=ON" ];
          # 2.1 installs its pkg-config file under the prefix twice over
          # when the library directory is given as an absolute path.
          postInstall = (old.postInstall or "") + ''
            if [ -d "$out$out/lib/pkgconfig" ]; then
              mkdir -p "$dev/lib/pkgconfig"
              mv "$out$out/lib/pkgconfig/"* "$dev/lib/pkgconfig/"
              rm -rf "$out/nix"
            fi
          '';
          postFixup = ''
            substituteInPlace "$dev/lib/cmake/LibtorrentRasterbar/LibtorrentRasterbarTargets-release.cmake" \
              --replace-quiet "\''${_IMPORT_PREFIX}/lib" "$out/lib"
          '';
        });

        # qBittorrent 5.3 is the first that builds on libtorrent 2.1.
        default = (pkgs.qbittorrent-nox.override { libtorrent-rasterbar = libtorrent; }).overrideAttrs (old: {
          version = "5.3.2";
          src = pkgs.fetchFromGitHub {
            owner = "qbittorrent";
            repo = "qBittorrent";
            tag = "release-5.3.2";
            hash = "sha256-i58l3seyScSVgneXQsuJbv5Thc9Kjjsn5CmGfSXZ59Y=";
          };
        });
      });
    };
}
