{
  description = "Nix flake for skim development";

  nixConfig = {
    extra-substituters = [ "https://skim.cachix.org" ];
    extra-trusted-public-keys = [ "skim.cachix.org-1:9IEr+Vug4/F2sY1uaXDuHOtqi+dUL1FJZeHTOsp8wkg=" ];
  };

  inputs.nixpkgs.url = "https://channels.nixos.org/nixpkgs-unstable/nixexprs.tar.xz";

  outputs =
    inputs:
    let
      inherit (inputs.nixpkgs) lib;
      systems = lib.systems.flakeExposed;
      eachSystem = lib.genAttrs systems;
      pkgsFor =
        system:
        import inputs.nixpkgs {
          inherit system;
          config.allowUnfreePredicate = pkg: builtins.elem (lib.getName pkg) [ "vagrant" ];
        };
    in
    {
      devShells = eachSystem (
        system:
        import ./nix/dev.nix {
          inherit lib;
          pkgs = pkgsFor system;
        }
      );

      # Toggle features with e.g. `skim.override { withImage = false; }`.
      packages = eachSystem (system: rec {
        skim = (pkgsFor system).callPackage ./nix/package.nix { };
        default = skim;
      });

      # Reuses the flake's build (not final.callPackage) so it hits the skim.cachix.org cache.
      overlays.default = final: prev: {
        skim = inputs.self.packages.${final.stdenv.hostPlatform.system}.default;
      };

      formatter = eachSystem (system: (pkgsFor system).nixfmt);
    };
}
