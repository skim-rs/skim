let
  # Cargo.toml is the source of truth for the default features.
  cargoToml = builtins.fromTOML (builtins.readFile ../Cargo.toml);
  isDefault = feature: builtins.elem feature cargoToml.features.default;
in
{
  lib,
  rustPlatform,
  installShellFiles,
  bashInteractive,
  zellij,
  ncurses,
  hexdump,
  withFrizbee ? isDefault "frizbee",
  withImage ? isDefault "image",
  withListen ? isDefault "listen",
}:
rustPlatform.buildRustPackage {
  pname = "skim";
  inherit (cargoToml.package) version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../src
      ../tests
      ../examples
      ../.config # nextest profiles
      ../benches # [[bench]] targets in Cargo.toml must exist
      ../man
      ../shell
      ../plugin
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;

  buildNoDefaultFeatures = true;
  buildFeatures = [
    "cli"
  ]
  ++ lib.optional withFrizbee "frizbee"
  ++ lib.optional withImage "image"
  ++ lib.optional withListen "listen";

  nativeBuildInputs = [ installShellFiles ];

  # The e2e tests drive sk through zellij.
  useNextest = true;
  # The release profile (fat LTO, 1 codegen unit) makes each test binary very slow to link.
  checkType = "debug";
  nativeCheckInputs = [
    bashInteractive # The shell tests use Readline widgets.
    zellij
    ncurses
    hexdump
  ];
  env.NEXTEST_PROFILE = "ci";
  __darwinAllowLocalNetworking = true;

  postInstall = ''
    install -D -m 444 plugin/skim.vim -t $out/share/vim-plugins/skim/plugin
    install -D -m 444 shell/* -t $out/share/skim
    installManPage man/man1/sk.1
    installShellCompletion --cmd sk \
      --bash shell/completion.bash \
      --fish shell/completion.fish \
      --nushell shell/completion.nu \
      --zsh shell/completion.zsh
  '';

  meta = {
    description = "Command-line fuzzy finder written in Rust";
    homepage = "https://github.com/skim-rs/skim";
    license = lib.licenses.mit;
    mainProgram = "sk";
  };
}
