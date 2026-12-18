# Reference material

- `basalt/`: pages from Basalt v0.8.0's documentation (MIT, © Jesús Gulfo, see `basalt/LICENSE`), copied so work packets can be built and tested offline. Basalt's own repository is the source of truth: https://github.com/jesdga95/basalt
- `fixtures/`: real outputs captured on the reference machine (RTX 5080 16 GB, 31 GB RAM, Windows 11, Qwen4-35B-A3B NVFP4, 2026-12-17):
  - `models.json`: Basalt's model list from its release
  - `basalt-plan.json`: `basalt --gpu-plan` output (verdict `ram`) with `mmap-experts`
  - `basalt-health.json`, `basalt-models.json`, `basalt-metrics.json`: `/health`, `/v1/models`, `/metrics` while serving
  - Reference `nvidia-smi --query-gpu=index,name,memory.total,memory.used,pcie.link.gen.max,pcie.link.width.max,driver_version,compute_cap --format=csv` output:
    `0, NVIDIA GeForce RTX 5080, 16303 MiB, 2227 MiB, 4, 16, 621.47, 12.0`
  - Reference `basalt doctor` (text): driver 621.47 (CUDA 13.5), GPU 0 RTX 5080 (12.0), cuBLAS 13.11.0, RAM 31 GiB total, Python 3.12.14, port 8080 free, no problems.
  - Model file `Qwen4-35B-A3B-NVFP4.basalt` is 34,384,266,513 bytes in repo `jesdga/Qwen4-35B-A3B-Basalt`.
