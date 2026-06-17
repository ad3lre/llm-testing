#!/usr/bin/env python3
"""Local ASR sidecar (faster-whisper, CUDA/CPU). Parakeet-compatible HTTP surface."""

from __future__ import annotations

import asyncio
import os
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import asynccontextmanager
from typing import Optional

import numpy as np
from fastapi import FastAPI, Header, Request
from fastapi.responses import JSONResponse
from pydantic import BaseModel

MODEL_ID = os.environ.get("WHISPER_MODEL") or os.environ.get(
    "WHISPER_MODEL_REPO", "turbo"
)
WHISPER_DEVICE = os.environ.get("WHISPER_DEVICE", "auto")
WHISPER_COMPUTE_TYPE = os.environ.get("WHISPER_COMPUTE_TYPE", "auto")

EXECUTOR = ThreadPoolExecutor(max_workers=1)
_ready = False
_model = None
_device = "cpu"
_compute_type = "int8"
_config_lock = threading.Lock()
_config = {
    "language": os.environ.get("WHISPER_LANGUAGE", "de").strip().lower(),
    "initial_prompt": os.environ.get("WHISPER_INITIAL_PROMPT", "").strip(),
    "min_samples": int(os.environ.get("WHISPER_MIN_SAMPLES", "1600")),
    "min_rms": float(os.environ.get("WHISPER_MIN_RMS", "0.006")),
    "max_no_speech_prob": float(os.environ.get("WHISPER_MAX_NO_SPEECH_PROB", "0.6")),
    "min_avg_logprob": float(os.environ.get("WHISPER_MIN_AVG_LOGPROB", "-1.0")),
    "temperatures": [
        float(x)
        for x in os.environ.get("WHISPER_TEMPERATURES", "0.0").split(",")
        if x.strip()
    ],
}


class AsrConfig(BaseModel):
    language: Optional[str] = None
    initial_prompt: Optional[str] = None
    min_rms: Optional[float] = None


def _gpu_vram_gb() -> Optional[float]:
    try:
        import torch

        if not torch.cuda.is_available():
            return None
        _props = torch.cuda.get_device_properties(0)
        return _props.total_memory / (1024**3)
    except Exception:
        return None


def _resolve_device() -> str:
    if WHISPER_DEVICE not in ("", "auto"):
        return WHISPER_DEVICE
    # Share the GPU with TTS: on ≤10 GB cards, ASR on CPU avoids CUDA OOM.
    vram_gb = _gpu_vram_gb()
    if vram_gb is not None and vram_gb <= 10.0:
        print(f"ASR: {vram_gb:.1f}GB VRAM — using CPU (TTS keeps GPU)")
        return "cpu"
    try:
        import torch

        if torch.cuda.is_available():
            return "cuda"
    except ImportError:
        pass
    return "cpu"


def _resolve_compute_type(device: str) -> str:
    if WHISPER_COMPUTE_TYPE not in ("", "auto"):
        return WHISPER_COMPUTE_TYPE
    return "float16" if device == "cuda" else "int8"


def _load_model(device: str, compute_type: str):
    from faster_whisper import WhisperModel

    print(f"loading faster-whisper model={MODEL_ID} device={device} compute={compute_type}")
    return WhisperModel(MODEL_ID, device=device, compute_type=compute_type)


def _reload_on_cpu() -> None:
    global _ready, _model, _device, _compute_type  # noqa: PLW0603
    _device = "cpu"
    _compute_type = "int8"
    _model = _load_model(_device, _compute_type)
    _ready = True


def _load():
    global _ready, _model, _device, _compute_type  # noqa: PLW0603
    if _model is not None:
        return

    _device = _resolve_device()
    _compute_type = _resolve_compute_type(_device)
    t0 = time.perf_counter()
    _model = _load_model(_device, _compute_type)
    with _config_lock:
        lang = _config["language"]
    warm = np.zeros(16000, dtype=np.float32)
    list(
        _model.transcribe(
            warm,
            language=None if lang in ("", "auto") else lang,
            temperature=_config["temperatures"] or 0.0,
            condition_on_previous_text=False,
            vad_filter=False,
        )[0]
    )
    _ready = True
    print(f"faster-whisper ready in {time.perf_counter() - t0:.1f}s")


def transcribe_pcm(pcm: bytes, sample_rate: int) -> dict:
    if not pcm:
        return {"text": "", "confidence": None}
    _load()

    with _config_lock:
        cfg = dict(_config)

    samples = np.frombuffer(pcm, dtype=np.int16).astype(np.float32) / 32768.0
    if sample_rate != 16000 and len(samples) > 0:
        ratio = 16000 / sample_rate
        out_len = int(round(len(samples) * ratio))
        idx = (np.arange(out_len) / ratio).astype(np.int64)
        idx = np.clip(idx, 0, len(samples) - 1)
        samples = samples[idx]

    if len(samples) < cfg["min_samples"]:
        return {"text": "", "confidence": None}

    rms = float(np.sqrt(np.mean(samples * samples)))
    if rms < cfg["min_rms"]:
        return {"text": "", "confidence": None}

    lang = None if cfg["language"] in ("", "auto") else cfg["language"]
    kwargs: dict = {
        "language": lang,
        "temperature": cfg["temperatures"] or 0.0,
        "condition_on_previous_text": False,
        "vad_filter": False,
    }
    if cfg["initial_prompt"]:
        kwargs["initial_prompt"] = cfg["initial_prompt"]

    t0 = time.perf_counter()
    try:
        segments, _info = _model.transcribe(samples, **kwargs)
    except RuntimeError as exc:
        if "out of memory" not in str(exc).lower() and "cuda" not in str(exc).lower():
            raise
        print(f"ASR CUDA OOM, reloading on CPU: {exc}")
        _reload_on_cpu()
        segments, _info = _model.transcribe(samples, **kwargs)
    parts = []
    for seg in segments:
        no_speech = getattr(seg, "no_speech_prob", 0.0) or 0.0
        avg_logprob = getattr(seg, "avg_logprob", 0.0) or 0.0
        if (
            no_speech > cfg["max_no_speech_prob"]
            and avg_logprob < cfg["min_avg_logprob"]
        ):
            continue
        parts.append(seg.text)
    text = " ".join(p.strip() for p in parts).strip()
    elapsed_ms = int((time.perf_counter() - t0) * 1000)
    print(f"asr[{lang}]: {elapsed_ms}ms → {text!r}")
    return {"text": text, "confidence": None}


@asynccontextmanager
async def lifespan(_app: FastAPI):
    loop = asyncio.get_running_loop()
    await loop.run_in_executor(EXECUTOR, _load)
    yield
    EXECUTOR.shutdown(wait=False)


app = FastAPI(title="Luma ASR Sidecar", lifespan=lifespan)


@app.get("/health")
def health():
    with _config_lock:
        cfg = dict(_config)
    return {
        "status": "ok",
        "engine": "faster-whisper",
        "model": MODEL_ID,
        "device": _device,
        "compute_type": _compute_type,
        "language": cfg["language"],
        "ready": _ready,
    }


@app.get("/config")
def get_config():
    with _config_lock:
        return dict(_config)


@app.post("/config")
def set_config(body: AsrConfig):
    with _config_lock:
        if body.language is not None:
            _config["language"] = body.language.strip().lower()
        if body.initial_prompt is not None:
            _config["initial_prompt"] = body.initial_prompt.strip()
        if body.min_rms is not None:
            _config["min_rms"] = body.min_rms
        updated = dict(_config)
    return {"ok": True, "config": updated}


@app.post("/transcribe")
async def transcribe(
    request: Request,
    x_sample_rate: Optional[str] = Header(default="16000"),
):
    pcm = await request.body()
    try:
        sample_rate = int(x_sample_rate or "16000")
    except ValueError:
        return JSONResponse(
            status_code=400,
            content={"error": f"invalid x-sample-rate: {x_sample_rate!r}"},
        )

    loop = asyncio.get_running_loop()
    try:
        return await loop.run_in_executor(EXECUTOR, transcribe_pcm, pcm, sample_rate)
    except Exception as exc:
        print(f"asr transcribe error: {exc}")
        return JSONResponse(
            status_code=503,
            content={"error": str(exc), "text": "", "confidence": None},
        )
