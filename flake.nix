{
  description = "A fast Java formatter in Rust, output-identical to google-java-format";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "aarch64-darwin" "x86_64-linux" "aarch64-linux" ];
      each = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      devShells = each (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            clippy
            rustfmt
            rust-analyzer
            hyperfine
            jdk25
            # Reference formatter: the official google-java-format 2.0.0 release jar, run on JDK 25.
            (google-java-format.override { jre = jdk25; })
          ];
        };
      });
    };
}
