#!/usr/bin/env python3
"""Local TTS sidecar (Chatterbox Multilingual / Turbo). Chatterbox-compatible HTTP API."""

from __future__ import annotations

import asyncio
import os
import queue
import re
import threading
from contextlib import asynccontextmanager
from pathlib import Path
from typing import Iterator, List, Optional, Tuple

import numpy as np
from fastapi import FastAPI, HTTPException
from fastapi.responses import StreamingResponse
from pydantic import BaseModel

ROOT = Path(__file__).resolve().parent.parent

TTS_DEVICE = os.environ.get("CHATTERBOX_DEVICE", "auto")
TTS_REFERENCE_WAV = os.environ.get("CHATTERBOX_REFERENCE_WAV", "").strip()
TTS_SAMPLE_RATE = int(os.environ.get("TTS_SAMPLE_RATE", "24000"))
MAX_PHRASE_CHARS = int(os.environ.get("TTS_MAX_PHRASE_CHARS", "280"))

_config_lock = threading.Lock()
_config = {
    "engine": os.environ.get("CHATTERBOX_ENGINE", "multilingual").strip().lower(),
    "language": os.environ.get("CHATTERBOX_LANGUAGE", "de").strip().lower(),
    "temperature": float(os.environ.get("CHATTERBOX_TEMPERATURE", "0.78")),
    "top_p": float(os.environ.get("CHATTERBOX_TOP_P", "0.92")),
    "top_k": int(os.environ.get("CHATTERBOX_TOP_K", "1000")),
    "repetition_penalty": float(os.environ.get("CHATTERBOX_REPETITION_PENALTY", "1.75")),
    "cfg_weight": float(os.environ.get("CHATTERBOX_CFG_WEIGHT", "0.35")),
    "exaggeration": float(os.environ.get("CHATTERBOX_EXAGGERATION", "0.35")),
    "reference_wav": TTS_REFERENCE_WAV,
}

STREAM_STEP = TTS_SAMPLE_RATE * 2 // 10

_Job = Tuple[List[str], Optional[str], Optional[str], "queue.Queue[Tuple[str, object]]"]
_task_q: "queue.Queue[Optional[_Job]]" = queue.Queue()
_worker_ready = threading.Event()
_worker_error: Optional[str] = None
_model_sr = TTS_SAMPLE_RATE
_device = "cpu"
_engine_loaded = ""


class SynthRequest(BaseModel):
    text: str
    voice: Optional[str] = None
    reference_wav: Optional[str] = None
    language: Optional[str] = None
    stream: bool = True
    format: str = "pcm_s16le"
    sample_rate: int = TTS_SAMPLE_RATE


class TtsConfig(BaseModel):
    engine: Optional[str] = None
    language: Optional[str] = None
    temperature: Optional[float] = None
    top_p: Optional[float] = None
    top_k: Optional[int] = None
    repetition_penalty: Optional[float] = None
    cfg_weight: Optional[float] = None
    exaggeration: Optional[float] = None
    reference_wav: Optional[str] = None


def _resolve_device() -> str:
    if TTS_DEVICE not in ("", "auto"):
        return TTS_DEVICE
    try:
        import torch

        if torch.cuda.is_available():
            return "cuda"
    except ImportError:
        pass
    return "cpu"


def _reference_wav(override: Optional[str] = None) -> Optional[str]:
    with _config_lock:
        configured = (_config.get("reference_wav") or "").strip()
    for candidate in (override, configured, None):
        if candidate and Path(candidate).is_file():
            return candidate
    voices_dir = ROOT / "models" / "voices"
    if voices_dir.is_dir():
        for pattern in ("default.wav", "reference.wav", "german.wav", "*.wav"):
            matches = sorted(voices_dir.glob(pattern))
            if matches:
                return str(matches[0])
    return None


def split_phrases(text: str) -> List[str]:
    text = text.strip()
    if not text:
        return []
    if len(text) <= MAX_PHRASE_CHARS:
        return [text]
    parts = re.split(r"(?<=[.!?])\s+", text)
    phrases: List[str] = []
    buf = ""
    for part in parts:
        part = part.strip()
        if not part:
            continue
        candidate = f"{buf} {part}".strip() if buf else part
        if len(candidate) <= MAX_PHRASE_CHARS:
            buf = candidate
        else:
            if buf:
                phrases.append(buf)
            if len(part) <= MAX_PHRASE_CHARS:
                buf = part
            else:
                for i in range(0, len(part), MAX_PHRASE_CHARS):
                    phrases.append(part[i : i + MAX_PHRASE_CHARS])
                buf = ""
    if buf:
        phrases.append(buf)
    return phrases


def float_to_pcm_s16le(samples: np.ndarray) -> bytes:
    if samples.dtype != np.float32:
        samples = samples.astype(np.float32)
    samples = np.clip(samples, -1.0, 1.0)
    return (samples * 32767.0).astype(np.int16).tobytes()


def iter_phrase_pcm(model, engine: str, text: str, language: str, reference_wav: Optional[str]) -> Iterator[bytes]:
    with _config_lock:
        cfg = dict(_config)

    if engine == "turbo":
        wav = model.generate(
            text,
            audio_prompt_path=reference_wav,
            temperature=cfg["temperature"],
            top_p=cfg["top_p"],
            top_k=cfg["top_k"],
            repetition_penalty=cfg["repetition_penalty"],
        )
    else:
        wav = model.generate(
            text,
            language_id=language,
            audio_prompt_path=reference_wav,
            temperature=cfg["temperature"],
            top_p=cfg["top_p"],
            repetition_penalty=cfg["repetition_penalty"],
            cfg_weight=cfg["cfg_weight"],
            exaggeration=cfg["exaggeration"],
        )

    audio = wav.squeeze().detach().cpu().numpy().astype(np.float32)
    if audio.size == 0:
        return
    pcm = float_to_pcm_s16le(audio)
    for i in range(0, len(pcm), STREAM_STEP):
        yield pcm[i : i + STREAM_STEP]


def _load_model(engine: str, device: str):
    if engine == "turbo":
        from chatterbox.tts_turbo import ChatterboxTurboTTS

        return ChatterboxTurboTTS.from_pretrained(device=device)
    from chatterbox.mtl_tts import ChatterboxMultilingualTTS

    return ChatterboxMultilingualTTS.from_pretrained(device=device)


def _chatterbox_worker() -> None:
    global _worker_error, _model_sr, _device, _engine_loaded  # noqa: PLW0603
    model = None
    try:
        _device = _resolve_device()
        with _config_lock:
            engine = _config["engine"]
        print(f"loading Chatterbox ({engine}) on {_device}")
        model = _load_model(engine, _device)
        _engine_loaded = engine
        _model_sr = int(getattr(model, "sr", TTS_SAMPLE_RATE))
        ref = _reference_wav()
        if ref:
            print(f"reference voice: {ref}")
        elif getattr(model, "conds", None) is None:
            raise RuntimeError(
                "Chatterbox needs a reference WAV (>5s) or built-in conds.pt"
            )
        print(f"chatterbox-{engine} ready @ {_model_sr} Hz")
        _worker_ready.set()

        while True:
            job = _task_q.get()
            if job is None:
                break
            phrases, reference_wav, language_override, result_q = job
            with _config_lock:
                engine = _config["engine"]
                language = language_override or _config["language"]

            if engine != _engine_loaded:
                print(f"reloading TTS engine {engine}")
                model = _load_model(engine, _device)
                _engine_loaded = engine
                _model_sr = int(getattr(model, "sr", TTS_SAMPLE_RATE))

            ref = _reference_wav(reference_wav)
            try:
                for phrase in phrases:
                    for chunk in iter_phrase_pcm(model, engine, phrase, language, ref):
                        result_q.put(("chunk", chunk))
                result_q.put(("done", None))
            except Exception as exc:
                result_q.put(("error", exc))
    except Exception as exc:
        _worker_error = str(exc)
        _worker_ready.set()
        print(f"chatterbox worker failed: {exc}")


def _start_worker() -> threading.Thread:
    t = threading.Thread(target=_chatterbox_worker, name="chatterbox-tts", daemon=True)
    t.start()
    return t


@asynccontextmanager
async def lifespan(_app: FastAPI):
    _start_worker()
    if not _worker_ready.wait(timeout=600):
        raise RuntimeError("Chatterbox worker did not become ready within 600s")
    if _worker_error:
        raise RuntimeError(f"Chatterbox worker failed: {_worker_error}")
    yield
    _task_q.put(None)


app = FastAPI(title="Luma TTS Sidecar", lifespan=lifespan)


@app.get("/health")
async def health():
    if _worker_error:
        raise HTTPException(
            status_code=503,
            detail={"status": "model_error", "engine": "chatterbox", "error": _worker_error},
        )
    if not _worker_ready.is_set():
        raise HTTPException(status_code=503, detail={"status": "loading", "engine": "chatterbox"})
    with _config_lock:
        cfg = dict(_config)
    return {
        "status": "ok",
        "engine": cfg["engine"],
        "language": cfg["language"],
        "device": _device,
        "sample_rate": _model_sr,
        "reference_wav": _reference_wav(),
        "temperature": cfg["temperature"],
        "exaggeration": cfg["exaggeration"],
    }


@app.get("/config")
def get_config():
    with _config_lock:
        return dict(_config)


@app.post("/config")
def set_config(body: TtsConfig):
    with _config_lock:
        if body.engine is not None:
            eng = body.engine.strip().lower()
            if eng not in ("turbo", "multilingual"):
                raise HTTPException(status_code=400, detail="engine must be turbo or multilingual")
            _config["engine"] = eng
        if body.language is not None:
            _config["language"] = body.language.strip().lower()
        if body.temperature is not None:
            _config["temperature"] = body.temperature
        if body.top_p is not None:
            _config["top_p"] = body.top_p
        if body.top_k is not None:
            _config["top_k"] = body.top_k
        if body.repetition_penalty is not None:
            _config["repetition_penalty"] = body.repetition_penalty
        if body.cfg_weight is not None:
            _config["cfg_weight"] = body.cfg_weight
        if body.exaggeration is not None:
            _config["exaggeration"] = body.exaggeration
        if body.reference_wav is not None:
            _config["reference_wav"] = body.reference_wav.strip()
        updated = dict(_config)
    return {"ok": True, "config": updated}


@app.post("/synthesize")
async def synthesize(req: SynthRequest):
    text = req.text.strip()
    if not text:
        raise HTTPException(status_code=400, detail="empty text")
    if _worker_error:
        raise HTTPException(status_code=503, detail=_worker_error)
    if not _worker_ready.is_set():
        raise HTTPException(status_code=503, detail="model loading")

    reference_wav = req.reference_wav
    if reference_wav and not Path(reference_wav).is_file():
        reference_wav = None
    phrases = split_phrases(text)
    result_q: "queue.Queue[Tuple[str, object]]" = queue.Queue()
    _task_q.put((phrases, reference_wav, req.language, result_q))

    async def stream():
        while True:
            while result_q.empty():
                await asyncio.sleep(0.005)
            kind, payload = result_q.get()
            if kind == "chunk":
                yield payload  # type: ignore[misc]
            elif kind == "done":
                break
            elif kind == "error":
                raise RuntimeError(str(payload)) from payload  # type: ignore[arg-type]

    headers = {"X-Audio-Sample-Rate": str(_model_sr)}
    return StreamingResponse(stream(), media_type="application/octet-stream", headers=headers)
