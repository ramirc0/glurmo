units := env("XDG_CONFIG_HOME", home_directory() / ".config") / "systemd/user"

# List the recipes.
default:
    @just --list

# Check formatting, lint with clippy, build the docs and run the tests.
check:
    cargo fmt --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p glurmo-web --target wasm32-unknown-unknown -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
    cargo test --workspace

# Run glurmo with arguments.
run *args:
    cargo run -- {{args}}

# Build the web view into crates/web/dist, which release builds of glurmo embed.
web:
    cd crates/web && trunk build --release

# Load the web view from a running server in headless Chromium, print its console and save a screenshot.
[positional-arguments]
web-check server out *args:
    node crates/web/check.mjs "$@"

# Write the busy fixture to OUT with every job in its own row and its first queue held twice over,
# about 1,400 rows.
busy-rows out:
    #!/usr/bin/env bash
    set -euo pipefail
    zstd -dc tests/fixtures/slurm-23.11/busy-15m.jsonl.zst | jq -c -s '
        def own: .name = "j\(.key.job)" | .array = null;
        def jobs: .call == "Jobs" and .answer.Ok;
        (first(.[] | select(jobs)).answer.Ok.Jobs | map(select(.state == "pending"))) as $queue
        | [range(1; 3) as $copy | $queue[] | .key.job += $copy * 10000000 | own] as $more
        | .[] | if jobs then .answer.Ok.Jobs |= map(own) + $more else . end
        ' > "{{out}}"

# Replay the busy fixture with about 1,400 rows, and fail if hovering a row slows down after 200
# rebuilds of the jobs table.
hover-check port="8793": web
    #!/usr/bin/env bash
    set -euo pipefail
    server=
    dir=$(mktemp -d -p "${SCRATCH:-${TMPDIR:-/tmp}}")
    trap '[ -n "$server" ] && kill "$server"; rm -rf "$dir"' EXIT
    just busy-rows "$dir/replay.jsonl"
    printf '(server: (listen: "127.0.0.1:{{port}}"))\n' > "$dir/config.ron"
    cargo build -q
    XDG_CONFIG_HOME="$dir" target/debug/glurmo --config "$dir/config.ron" \
        serve --replay "$dir/replay.jsonl" --speed 1000 2> "$dir/serve.log" &
    server=$!
    until grep -q "replay ran out" "$dir/serve.log"; do kill -0 "$server"; sleep 0.2; done
    SCRATCH="$dir" node crates/web/check.mjs http://127.0.0.1:{{port}} "$dir/jobs.png" \
        --query '?layout=jobs' --eval "$(cat crates/web/hover-check.js)"

# Run the tests with the store on TimescaleDB, and the ignored store tests that need a server: start
# TimescaleDB 2.32.0 on PostgreSQL 18 from its image under Apptainer, on a Unix socket in a scratch
# directory, and stop it afterwards. Its database sorts text by English rules, as many servers do.
timescale-check:
    #!/usr/bin/env bash
    set -euo pipefail
    image=docker://timescale/timescaledb@sha256:83952d54cfc74d9aebe4aba6ecf2af829c2bcf1f30058dded4c18ab3720a247a
    scratch="${SCRATCH:-${TMPDIR:-/tmp}}"
    export APPTAINER_CACHEDIR="${APPTAINER_CACHEDIR:-$scratch/apptainer}"
    mkdir -p "$APPTAINER_CACHEDIR"
    dir=$(mktemp -d -p "$scratch")
    in_image() { apptainer exec --bind "$dir" "$image" "$@"; }
    trap 'in_image pg_ctl -D "$dir/data" -m fast -w stop > /dev/null || true; rm -rf "$dir"' EXIT
    in_image initdb -D "$dir/data" --auth=trust > "$dir/initdb.log"
    in_image postgres -D "$dir/data" -k "$dir" -c listen_addresses= \
        -c shared_preload_libraries=timescaledb -c timescaledb.telemetry_level=off \
        > "$dir/server.log" 2>&1 &
    server=$!
    until in_image pg_isready -q -h "$dir"; do kill -0 "$server"; sleep 0.2; done
    in_image psql -q -h "$dir" -d postgres -c "CREATE DATABASE glurmo TEMPLATE template0
        LOCALE_PROVIDER icu ICU_LOCALE 'en-US' LOCALE 'C.UTF-8'"
    in_image psql -q -h "$dir" -d glurmo -c 'CREATE EXTENSION timescaledb'
    export GLURMO_TEST_TIMESCALE="host=$dir dbname=glurmo"
    cargo test
    cargo test -- --ignored store::

# Build a static musl binary at target/x86_64-unknown-linux-musl/release/glurmo. It runs on any x86-64 Linux.
static: web
    cargo build --release --target x86_64-unknown-linux-musl

# Install the static binary as ~/.local/bin/glurmo, the systemd user units, and the logrotate config as
# ~/.config/glurmo/logrotate.conf, then restart glurmo if it runs. Host settings live in the units'
# drop-ins, which this leaves alone.
install: static
    mkdir -p ~/.local/bin "{{units}}" ~/.config/glurmo ~/.local/state/glurmo
    install -m 755 target/x86_64-unknown-linux-musl/release/glurmo ~/.local/bin/
    install -m 644 systemd/*.service systemd/*.timer "{{units}}"
    install -m 644 systemd/glurmo.logrotate ~/.config/glurmo/logrotate.conf
    systemctl --user daemon-reload
    systemctl --user try-restart glurmo

# Build a dynamic glibc binary at target/release/glurmo. It runs only where glibc is at least as new as here.
release: web
    cargo build --release

# Build the experimental gpui view into crates/gpui/dist, which glurmo serves under /gpui/.
gpui-web:
    cd crates/gpui && trunk build --release --public-url /gpui/

# Render the gpui view offscreen into crates/gpui/target/shot.png, on the lavapipe software Vulkan
# driver so that no GPU is claimed.
gpui-shot:
    cd crates/gpui && VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json cargo test --no-default-features -- --ignored

# Lint the gpui view natively and for the browser, then run its tests.
gpui-lint:
    cd crates/gpui && cargo fmt --check
    cd crates/gpui && cargo clippy --no-default-features --all-targets -- -D warnings
    cd crates/gpui && cargo clippy --target wasm32-unknown-unknown -- -D warnings
    cd crates/gpui && cargo test --no-default-features

# Replay the busy fixture at 5× into the gpui view in headless Chromium, cut the stream for 3 s, and
# fail on any console error or if the stream does not resume. The screenshot lands in OUT.
gpui-check out port="8795": gpui-web
    #!/usr/bin/env bash
    set -euo pipefail
    server=
    dir=$(mktemp -d -p "${SCRATCH:-${TMPDIR:-/tmp}}")
    trap '[ -n "$server" ] && kill "$server"; rm -rf "$dir"' EXIT
    zstd -dc tests/fixtures/slurm-23.11/busy-15m.jsonl.zst > "$dir/replay.jsonl"
    printf '(server: (listen: "127.0.0.1:{{port}}"))\n' > "$dir/config.ron"
    cargo build -q
    XDG_CONFIG_HOME="$dir" target/debug/glurmo --config "$dir/config.ron" \
        serve --replay "$dir/replay.jsonl" --speed 5 2> "$dir/serve.log" &
    server=$!
    until grep -q "serving on" "$dir/serve.log"; do kill -0 "$server"; sleep 0.2; done
    SCRATCH="$dir" node crates/web/check.mjs http://127.0.0.1:{{port}} "{{out}}" --query gpui/ --pull 3

# Replay the busy fixture with about 1,400 rows at 10× to the web view, then to the gpui view, each in
# the jobs layout from a fresh server. Print each one's first paint, main-thread time over 20 s and
# pointer step times, and save their screenshots in the directory OUT.
gpui-compare out port="8796": web gpui-web
    #!/usr/bin/env bash
    set -euo pipefail
    server=
    dir=$(mktemp -d -p "${SCRATCH:-${TMPDIR:-/tmp}}")
    trap '[ -n "$server" ] && kill "$server"; rm -rf "$dir"' EXIT
    mkdir -p "{{out}}"
    just busy-rows "$dir/replay.jsonl"
    printf '(server: (listen: "127.0.0.1:{{port}}"))\n' > "$dir/config.ron"
    cargo build -q
    for view in web gpui; do
        query=$([ "$view" = web ] && echo '?layout=jobs' || echo 'gpui/')
        XDG_CONFIG_HOME="$dir" target/debug/glurmo --config "$dir/config.ron" \
            serve --replay "$dir/replay.jsonl" --speed 10 2> "$dir/serve.log" &
        server=$!
        until grep -q "serving on" "$dir/serve.log"; do kill -0 "$server"; sleep 0.2; done
        echo "== $view"
        SCRATCH="$dir" node crates/web/check.mjs http://127.0.0.1:{{port}} "{{out}}/$view.png" \
            --query "$query" --metrics 20 --eval "$(cat crates/web/pointer-check.js)" | grep -v Limits
        kill "$server"
        wait "$server" || true
        server=
    done
