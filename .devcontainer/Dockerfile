FROM mcr.microsoft.com/devcontainers/rust:1-bookworm

ENV DEBIAN_FRONTEND=noninteractive

# Enable i386 multiarch for running/inspecting the native 32-bit WP 8.1 binary
RUN dpkg --add-architecture i386 \
    && apt-get update \
    && apt-get install -y --no-install-recommends \
        # Build & GUI deps (fltk-rs and FreeType)
        cmake \
        g++ \
        pkg-config \
        ninja-build \
        libx11-dev \
        libxext-dev \
        libxft-dev \
        libxinerama-dev \
        libxcursor-dev \
        libxrender-dev \
        libxfixes-dev \
        libpango1.0-dev \
        libgl1-mesa-dev \
        libglu1-mesa-dev \
        libfreetype-dev \
        libfontconfig1-dev \
        # RE & triage tools
        binutils \
        file \
        gdb \
        strace \
        ltrace \
        p7zip-full \
        dpkg-dev \
        curl \
        wget \
        ca-certificates \
        gnupg \
        # Headless differential testing
        xvfb \
        imagemagick \
        xdotool \
        x11-utils \
        xfonts-utils \
        xfonts-base \
        xfonts-75dpi \
        xfonts-100dpi \
    && rm -rf /var/lib/apt/lists/*

# Debian 12 (bookworm) does not include openjdk-21-jdk in default repos;
# install Eclipse Temurin 21 JDK pinned to host arch for headless Ghidra (analyzeHeadless).
RUN mkdir -p /etc/apt/keyrings \
    && wget -qO - https://packages.adoptium.net/artifactory/api/gpg/key/public \
       | gpg --dearmor -o /etc/apt/keyrings/adoptium.gpg \
    && echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/adoptium.gpg] https://packages.adoptium.net/artifactory/deb bookworm main" \
       > /etc/apt/sources.list.d/adoptium.list \
    && apt-get update \
    && apt-get install -y --no-install-recommends temurin-21-jdk \
    && ln -sfn /usr/lib/jvm/temurin-21-jdk-* /usr/lib/jvm/java-21 \
    && rm -rf /var/lib/apt/lists/*

ENV JAVA_HOME=/usr/lib/jvm/java-21
