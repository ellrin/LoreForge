#!/usr/bin/env python3
"""LoreForge Granite Embedding 748M Vision R2 worker (one-shot CLI + idle-unloading HTTP server).

Produces L2-normalized 768-dim single vectors (`sentence_embedding`) for compact 1.5 KiB/page
SQLite storage and runs on-the-fly MaxSim multi-vector reranking over top-K candidate pages.
"""

from __future__ import annotations

import argparse
import http.server
import json
import os
import shutil
import sys
import tempfile
import threading
import time
from pathlib import Path
from typing import Any


def render_pdf_pages(pdf_path: str, pages: list[int] | None, max_pages: int | None, dpi: int = 120) -> tuple[list[tuple[int, str]], str | None]:
    import pypdfium2 as pdfium

    doc = pdfium.PdfDocument(pdf_path)
    total = len(doc)
    if pages:
        want = [p for p in pages if 1 <= p <= total]
    elif max_pages is not None and max_pages > 0:
        want = list(range(1, min(total, max_pages) + 1))
    else:
        want = list(range(1, total + 1))

    if not want:
        doc.close()
        return [], None

    scale = dpi / 72.0
    tmp_dir = tempfile.mkdtemp(prefix="lore-embed-")
    out: list[tuple[int, str]] = []
    for pno in want:
        page = doc[pno - 1]
        img = page.render(scale=scale).to_pil().convert("RGB")
        png_path = os.path.join(tmp_dir, f"page-{pno:04d}.png")
        img.save(png_path, format="PNG")
        out.append((pno, png_path))
    doc.close()
    return out, tmp_dir


class EmbedEngine:
    def __init__(self, model_path: str):
        self.model_path = model_path
        self._lock = threading.Lock()
        self.model: Any = None
        self.device: str = "cpu"

    def ensure_loaded(self) -> None:
        if self.model is not None:
            return
        import torch
        from sentence_transformers import MultiVectorEncoder

        if torch.backends.mps.is_available():
            self.device = "mps"
            dtype = torch.float16
        else:
            self.device = "cpu"
            dtype = torch.float32

        self.model = MultiVectorEncoder(
            self.model_path,
            device=self.device,
            trust_remote_code=True,
            model_kwargs={"dtype": dtype},
        )

    def _extract_single(self, feat: dict[str, Any]) -> list[float]:
        import torch

        vec = feat["sentence_embedding"]
        if isinstance(vec, torch.Tensor):
            vec = vec.detach().float().cpu()
            norm = torch.linalg.norm(vec)
            if norm > 0:
                vec = vec / norm
            return [round(float(x), 6) for x in vec.tolist()]
        return [float(x) for x in vec]

    def encode_queries(self, queries: list[str]) -> dict[str, Any]:
        with self._lock:
            self.ensure_loaded()
            t0 = time.perf_counter()
            feats = self.model.encode_query(queries, output_value=None)
            vectors = [self._extract_single(f) for f in feats]
            return {
                "device": self.device,
                "dim": len(vectors[0]) if vectors else 0,
                "vectors": vectors,
                "elapsed_ms": int((time.perf_counter() - t0) * 1000),
            }

    def encode_file_pages(
        self,
        path: str,
        pages: list[int] | None = None,
        max_pages: int | None = None,
        dpi: int = 120,
    ) -> dict[str, Any]:
        with self._lock:
            self.ensure_loaded()
            t0 = time.perf_counter()
            p = Path(path)
            if not p.is_file():
                raise FileNotFoundError(f"file not found: {path}")

            ext = p.suffix.lower()
            tmp_dir = None
            try:
                if ext == ".pdf":
                    rendered, tmp_dir = render_pdf_pages(str(p), pages, max_pages, dpi=dpi)
                else:
                    rendered = [(1, str(p))]

                if not rendered:
                    return {"device": self.device, "file": str(p), "pages": [], "elapsed_ms": 0}

                from PIL import Image

                imgs = [Image.open(png).convert("RGB") for _, png in rendered]
                feats = self.model.encode_document(imgs, output_value=None)
                out_pages = []
                for (pno, _), f in zip(rendered, feats):
                    out_pages.append({"page": pno, "vector": self._extract_single(f)})
                return {
                    "device": self.device,
                    "file": str(p),
                    "pages": out_pages,
                    "elapsed_ms": int((time.perf_counter() - t0) * 1000),
                }
            finally:
                if tmp_dir:
                    shutil.rmtree(tmp_dir, ignore_errors=True)

    def rerank(self, query: str, candidates: list[dict[str, Any]], dpi: int = 120) -> dict[str, Any]:
        """Compute on-the-fly MaxSim multi-vector scores for top-K candidate pages."""
        with self._lock:
            self.ensure_loaded()
            t0 = time.perf_counter()
            from PIL import Image

            tmp_dirs: list[str] = []
            imgs: list[Any] = []
            valid_idx: list[int] = []
            try:
                for i, c in enumerate(candidates):
                    fpath = c["path"]
                    pno = int(c.get("page", 1))
                    if not os.path.isfile(fpath):
                        continue
                    if fpath.lower().endswith(".pdf"):
                        rendered, td = render_pdf_pages(fpath, [pno], None, dpi=dpi)
                        if td:
                            tmp_dirs.append(td)
                        if not rendered:
                            continue
                        imgs.append(Image.open(rendered[0][1]).convert("RGB"))
                    else:
                        imgs.append(Image.open(fpath).convert("RGB"))
                    valid_idx.append(i)

                scores_out = [None] * len(candidates)
                if imgs:
                    q_emb = self.model.encode_query([query])
                    p_emb = self.model.encode_document(imgs)
                    sims = self.model.similarity(q_emb, p_emb)[0].tolist()
                    for idx, sc in zip(valid_idx, sims):
                        scores_out[idx] = round(float(sc), 6)

                return {
                    "device": self.device,
                    "scores": scores_out,
                    "elapsed_ms": int((time.perf_counter() - t0) * 1000),
                }
            finally:
                for td in tmp_dirs:
                    shutil.rmtree(td, ignore_errors=True)


def run_server(model_path: str, port: int, idle_secs: int) -> None:
    engine = EmbedEngine(model_path)
    last_activity = [time.monotonic()]
    shutdown_flag = threading.Event()

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: Any) -> None:
            pass

        def _send(self, status: int, body: dict[str, Any]) -> None:
            raw = json.dumps(body, ensure_ascii=False).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def do_GET(self) -> None:
            last_activity[0] = time.monotonic()
            if self.path == "/health":
                self._send(200, {"ok": True, "model": model_path, "loaded": engine.model is not None})
            else:
                self._send(404, {"error": "not found"})

        def do_POST(self) -> None:
            last_activity[0] = time.monotonic()
            length = int(self.headers.get("Content-Length", "0"))
            raw = self.rfile.read(length) if length > 0 else b"{}"
            try:
                payload = json.loads(raw.decode("utf-8"))
            except Exception as exc:
                self._send(400, {"error": f"invalid json: {exc}"})
                return

            if self.path == "/shutdown":
                self._send(200, {"ok": True})
                shutdown_flag.set()
                return

            try:
                if self.path == "/encode_query":
                    res = engine.encode_queries(payload["queries"])
                elif self.path == "/encode_file":
                    res = engine.encode_file_pages(
                        path=payload["path"],
                        pages=payload.get("pages"),
                        max_pages=payload.get("max_pages"),
                        dpi=int(payload.get("dpi", 120)),
                    )
                elif self.path == "/rerank":
                    res = engine.rerank(
                        query=payload["query"],
                        candidates=payload["candidates"],
                        dpi=int(payload.get("dpi", 120)),
                    )
                else:
                    self._send(404, {"error": "not found"})
                    return
                last_activity[0] = time.monotonic()
                self._send(200, res)
            except Exception as exc:
                self._send(500, {"error": str(exc)})

    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
    actual_port = server.server_address[1]
    print(json.dumps({"ready": True, "port": actual_port, "model": model_path}), flush=True)

    def watchdog() -> None:
        while not shutdown_flag.is_set():
            time.sleep(5)
            if idle_secs > 0 and (time.monotonic() - last_activity[0]) >= idle_secs:
                shutdown_flag.set()
                break
        server.shutdown()

    threading.Thread(target=watchdog, daemon=True).start()
    try:
        server.serve_forever()
    finally:
        server.server_close()


def main() -> None:
    parser = argparse.ArgumentParser(description="LoreForge Granite Embedding Vision R2 worker")
    parser.add_argument("--model", required=True)
    parser.add_argument("--serve", action="store_true")
    parser.add_argument("--port", type=int, default=0)
    parser.add_argument("--idle-secs", type=int, default=180)
    parser.add_argument("--query", help="Encode one query string")
    parser.add_argument("--file", help="Encode pages of a PDF or image")
    parser.add_argument("--max-pages", type=int)
    parser.add_argument("--dpi", type=int, default=120)
    args = parser.parse_args()

    if args.serve:
        run_server(args.model, args.port, args.idle_secs)
        return

    engine = EmbedEngine(args.model)
    if args.query is not None:
        print(json.dumps(engine.encode_queries([args.query]), ensure_ascii=False))
    elif args.file is not None:
        print(json.dumps(engine.encode_file_pages(args.file, max_pages=args.max_pages, dpi=args.dpi), ensure_ascii=False))
    else:
        print(json.dumps({"error": "--serve, --query, or --file required"}), file=sys.stderr)
        sys.exit(2)


if __name__ == "__main__":
    main()
