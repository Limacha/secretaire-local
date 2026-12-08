# =====================================================================
# STAGE 1: BUILDER (Build-time dependencies ONLY)
# WHY: Keeping Rust, CMake, GCC, and Clang in a separate build stage
# ensures none of these heavy tools end up in the final runtime image.
# =====================================================================
FROM docker.io/library/rust:1-slim-bookworm AS builder

# Install C/C++ toolchain, CMake, and libclang required to compile llama.cpp
# WHY: llama-cpp-sys-2 invokes CMake to build llama.cpp and bindgen (which needs libclang)
# to generate safe Rust bindings. --no-install-recommends avoids unnecessary extra packages.
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    cmake \
    clang \
    libclang-dev \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build

# Layer caching trick: compile dependencies BEFORE copying real source code
# WHY: Compiling llama.cpp takes several minutes. By building a dummy main.rs first
# with only Cargo.toml, Podman/Docker caches the compiled llama.cpp layer and reuses it
# whenever we edit our own Rust code in Step 5.
COPY Cargo.toml ./
RUN mkdir -p src \
    && printf 'fn main() {}\n' > src/main.rs \
    && cargo build --release \
    && rm -rf src

# Now copy the real Rust source code and build the actual application
# WHY: touch forces Cargo to recognize src/main.rs as newer than the cached dummy binary.
COPY src ./src
RUN touch src/main.rs && cargo build --release

# =====================================================================
# STAGE 2: MINIMAL RUNTIME (Zero build tools, zero compiler)
# WHY: Produces a small, clean runtime environment containing only the
# compiled executable and the minimal OS C++ runtime library needed by llama.cpp.
# =====================================================================
FROM docker.io/library/debian:bookworm-slim AS runtime

# Install only the minimal C++ standard runtime and OpenMP runtime libraries
# WHY: llama.cpp compiled with GCC/OpenMP links dynamically to libstdc++ and libgomp
# by default on Debian. Adding libgomp1 guarantees the binary starts cleanly without
# shipping the full compiler suite.
RUN apt-get update && apt-get install -y --no-install-recommends \
    libgomp1 \
    && rm -rf /var/lib/apt/lists/*

# Create a dedicated non-root user for security
# WHY: Running an application as root inside a container is unnecessary and increases
# risk if a bug ever occurs.
RUN useradd --create-home --shell /bin/sh secretaire

WORKDIR /app

# Copy ONLY the final compiled executable from Stage 1
COPY --from=builder /build/target/release/secretaire /usr/local/bin/secretaire

# Prepare the mount point for persistent data (model, calendar, logs, backups, drafts)
RUN mkdir -p /app/data && chown secretaire:secretaire /app/data

USER secretaire

# Point the program to the mounted data directory via an environment variable
ENV SECRETAIRE_DATA_DIR="/app/data"

ENTRYPOINT ["/usr/local/bin/secretaire"]