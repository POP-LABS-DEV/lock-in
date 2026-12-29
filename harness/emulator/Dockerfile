# google_apis, not google_apis_playstore: Play images refuse dpm set-device-owner.
# API 35 is pinned so the image does not follow whatever the Pixel is running.
FROM ubuntu:24.04

ENV DEBIAN_FRONTEND=noninteractive \
    ANDROID_SDK_ROOT=/opt/android-sdk \
    ANDROID_HOME=/opt/android-sdk \
    ANDROID_AVD_HOME=/avd \
    ANDROID_USER_HOME=/root/.android \
    LANG=C.UTF-8 \
    LOCKIN_HARNESS_API=35 \
    LOCKIN_HARNESS_IMAGE_PKG=system-images;android-35;google_apis;x86_64

RUN apt-get update && apt-get install -y --no-install-recommends \
        bash \
        ca-certificates \
        curl \
        unzip \
        openjdk-21-jre-headless \
        libc6 \
        libgcc-s1 \
        libstdc++6 \
        zlib1g \
        libnss3 \
        libx11-6 \
        libx11-xcb1 \
        libxcb1 \
        libxcomposite1 \
        libxcursor1 \
        libxi6 \
        libxtst6 \
        libxdamage1 \
        libxext6 \
        libxfixes3 \
        libxrandr2 \
        libxrender1 \
        libxkbcommon0 \
        libdbus-1-3 \
        libfontconfig1 \
        libfreetype6 \
        libglib2.0-0 \
        libpulse0 \
        libasound2t64 \
        libgl1 \
        libegl1 \
        libgles2 \
        libdrm2 \
        libgbm1 \
        libpng16-16 \
        libexpat1 \
        libuuid1 \
        libbsd0 \
        libncurses6 \
        libtinfo6 \
        libvulkan1 \
        mesa-vulkan-drivers \
    && rm -rf /var/lib/apt/lists/*

ENV PATH="${ANDROID_SDK_ROOT}/cmdline-tools/latest/bin:${ANDROID_SDK_ROOT}/platform-tools:${ANDROID_SDK_ROOT}/emulator:${PATH}"

RUN set -eux \
    && mkdir -p "${ANDROID_SDK_ROOT}/cmdline-tools" /root/.android \
    && touch /root/.android/repositories.cfg \
    && curl -fsSL -o /tmp/cmdtools.zip \
        https://dl.google.com/android/repository/commandlinetools-linux-15859902_latest.zip \
    && unzip -q /tmp/cmdtools.zip -d /tmp/cmdtools \
    && mkdir -p "${ANDROID_SDK_ROOT}/cmdline-tools/latest" \
    && mv /tmp/cmdtools/cmdline-tools/* "${ANDROID_SDK_ROOT}/cmdline-tools/latest/" \
    && rm -rf /tmp/cmdtools /tmp/cmdtools.zip \
    && yes | sdkmanager --sdk_root="${ANDROID_SDK_ROOT}" --licenses >/dev/null || true \
    && sdkmanager --sdk_root="${ANDROID_SDK_ROOT}" --install \
        "platform-tools" \
        "emulator" \
        "platforms;android-35" \
        "system-images;android-35;google_apis;x86_64" \
    && find "${ANDROID_SDK_ROOT}/system-images" -maxdepth 4 -type d \
    && find "${ANDROID_SDK_ROOT}/emulator" -name qemu-system-x86_64 -type f \
    && test ! -d "${ANDROID_SDK_ROOT}/system-images/android-35/google_apis_playstore"

# After the SDK layer so a missing host library does not re-download the system image.
# qemu links the emulator's private libs via LD_LIBRARY_PATH; libxkbfile is a real system dep.
RUN apt-get update && apt-get install -y --no-install-recommends libxkbfile1 socat \
    && rm -rf /var/lib/apt/lists/*

RUN set -eux \
    && test -d "${ANDROID_SDK_ROOT}/system-images/android-35/google_apis/x86_64" \
    && qemu="$(find "${ANDROID_SDK_ROOT}/emulator" -name qemu-system-x86_64 -type f | head -n 1)" \
    && test -n "${qemu}" \
    && libdir="${ANDROID_SDK_ROOT}/emulator/lib64" \
    && LD_LIBRARY_PATH="${libdir}:${libdir}/qt/lib:${libdir}/gles_swiftshader:${ANDROID_SDK_ROOT}/emulator/qemu/linux-x86_64" \
        ldd "${qemu}" | tee /tmp/qemu-ldd.txt \
    && if grep 'not found' /tmp/qemu-ldd.txt; then exit 1; fi

COPY entrypoint.sh /entrypoint.sh
RUN chmod 755 /entrypoint.sh

EXPOSE 5554 5555
ENTRYPOINT ["/entrypoint.sh"]
