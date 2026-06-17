"""OpenAI-compatible API gateway in front of local Ollama (auth + read-only model mgmt)."""
from __future__ import annotations

import os
from typing import AsyncIterator

import httpx
from fastapi import FastAPI, HTTPException, Request
from fastapi.responses import Response, StreamingResponse

OLLAMA_URL = os.environ.get("OLLAMA_URL", "http://127.0.0.1:11434").rstrip("/")
API_KEY = os.environ.get("OLLAMA_API_KEY", "")
LISTEN_HOST = os.environ.get("OLLAMA_API_LISTEN_HOST", "0.0.0.0")
LISTEN_PORT = int(os.environ.get("OLLAMA_API_LISTEN_PORT", "11435"))

BLOCKED_PREFIXES = (
    "api/pull",
    "api/push",
    "api/delete",
    "api/create",
    "api/copy",
    "api/blobs",
)

HOP_HEADERS = frozenset(
    {
        "host",
        "authorization",
        "content-length",
        "transfer-encoding",
        "connection",
    }
)

app = FastAPI(title="Ollama OpenAI API", docs_url=None, redoc_url=None)


def verify_key(request: Request) -> None:
    if not API_KEY:
        raise HTTPException(status_code=500, detail="OLLAMA_API_KEY not configured")
    auth = request.headers.get("Authorization", "")
    token = auth[7:] if auth.startswith("Bearer ") else ""
    if token != API_KEY:
        raise HTTPException(status_code=401, detail="Invalid API key")


def blocked(path: str) -> bool:
    normalized = path.lstrip("/")
    return any(
        normalized == prefix or normalized.startswith(f"{prefix}/")
        for prefix in BLOCKED_PREFIXES
    )


def forward_headers(request: Request) -> dict[str, str]:
    return {
        k: v
        for k, v in request.headers.items()
        if k.lower() not in HOP_HEADERS
    }


@app.get("/health")
async def health() -> dict[str, str]:
    return {"status": "ok", "backend": OLLAMA_URL}


@app.api_route(
    "/{full_path:path}",
    methods=["GET", "POST", "PUT", "DELETE", "PATCH", "OPTIONS"],
)
async def proxy(full_path: str, request: Request) -> Response:
    if request.method == "OPTIONS":
        return Response(status_code=204)

    verify_key(request)

    path = full_path.lstrip("/")
    if blocked(path):
        raise HTTPException(status_code=403, detail="endpoint disabled on this gateway")

    url = f"{OLLAMA_URL}/{path}"
    body = await request.body()
    headers = forward_headers(request)
    timeout = httpx.Timeout(600.0, connect=15.0)

    async with httpx.AsyncClient(timeout=timeout) as client:
        upstream = client.build_request(
            request.method,
            url,
            params=request.query_params,
            headers=headers,
            content=body if body else None,
        )
        response = await client.send(upstream, stream=True)

        async def body_iter() -> AsyncIterator[bytes]:
            try:
                async for chunk in response.aiter_bytes():
                    yield chunk
            finally:
                await response.aclose()

        passthrough = {
            k: v
            for k, v in response.headers.items()
            if k.lower() not in ("content-encoding", "transfer-encoding", "connection")
        }

        return StreamingResponse(
            body_iter(),
            status_code=response.status_code,
            headers=passthrough,
            media_type=response.headers.get("content-type"),
        )


if __name__ == "__main__":
    import uvicorn

    uvicorn.run(app, host=LISTEN_HOST, port=LISTEN_PORT, log_level="info")
