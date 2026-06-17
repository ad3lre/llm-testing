#!/usr/bin/env bash
# System packages that require sudo. Run once on a fresh Ubuntu 24.04 host:
#   sudo bash scripts/install-system-deps.sh
set -euo pipefail

export DEBIAN_FRONTEND=noninteractive

KERNEL="$(uname -r)"

apt-get update
apt-get install -y \
  build-essential \
  pkg-config \
  libssl-dev \
  curl \
  git \
  python3.12 \
  python3.12-venv \
  python3-pip \
  linux-headers-"${KERNEL}" \
  dkms

# NVIDIA: headless server driver 580+ for Turing (sm_75) with Ollama 0.30 CUDA.
# The no-dkms metapackage needs matching prebuilt kernel modules for the running kernel.
apt-get install -y \
  nvidia-headless-no-dkms-580-server \
  nvidia-utils-580-server \
  "linux-modules-nvidia-580-server-${KERNEL}"

echo ""
echo "==> NVIDIA driver installed. Reboot required if /dev/nvidia* is missing:"
echo "    ls /dev/nvidia* && nvidia-smi"
echo ""
echo "==> After reboot, configure Ollama GPU and finish user-space setup:"
echo "    sudo bash scripts/configure-ollama-gpu.sh"
echo "    bash scripts/install-user-deps.sh"
