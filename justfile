# Install or update the `repoctl` binary in PATH from this checkout.
install:
    cargo install --path . --locked --force
    @echo "installed: $(command -v repoctl)"
    repoctl --version
