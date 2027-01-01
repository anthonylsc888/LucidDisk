import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { formatBytes } from "../lib/format";
import { useI18n } from "../lib/i18n";
import { getStoredTheme, getThemeById, type ThemeOption } from "../lib/theme";
import type { EntryDto } from "../types";

interface RectEntry {
  x: number;
  y: number;
  w: number;
  h: number;
  color: number;
  nodeId: number;
  depth: number;
}

interface TreemapWebGLProps {
  hasScan: boolean;
  scanVersion: number;
  rootId: number;
  selectedId: number | null;
  extFilter: string | null;
  maxDepth: number;
  onSelect: (nodeId: number) => void;
  onZoom: (nodeId: number) => void;
  onContextMenu?: (e: React.MouseEvent, nodeId: number) => void;
  onDimensionsChange?: (w: number, h: number) => void;
}

const VERT_SRC = `#version 300 es
precision highp float;
layout(location = 0) in vec2 aQuad;
layout(location = 1) in vec4 aRect;
layout(location = 2) in vec3 aColor;
layout(location = 3) in float aSelected;

uniform vec2 uResolution;

out vec2 vUv;
out vec3 vColor;
out vec2 vSize;
out float vSelected;

void main() {
  vec2 pos = aRect.xy + aQuad * aRect.zw;
  vec2 clip = (pos / uResolution) * 2.0 - 1.0;
  gl_Position = vec4(clip.x, -clip.y, 0.0, 1.0);
  vUv = aQuad;
  vColor = aColor;
  vSize = aRect.zw;
  vSelected = aSelected;
}
`;

const FRAG_SRC = `#version 300 es
precision highp float;
in vec2 vUv;
in vec3 vColor;
in vec2 vSize;
in float vSelected;
uniform float uLightMode;
out vec4 fragColor;

void main() {
  vec2 px = vUv * vSize;
  float edgeX = min(px.x, vSize.x - px.x);
  float edgeY = min(px.y, vSize.y - px.y);
  float border = min(edgeX, edgeY);

  if (border < 0.85) {
    if (vSelected > 0.5) {
      fragColor = uLightMode > 0.5 ? vec4(0.07, 0.07, 0.1, 0.95) : vec4(1.0, 1.0, 1.0, 0.95);
    } else {
      fragColor = uLightMode > 0.5 ? vec4(0.96, 0.97, 0.98, 0.95) : vec4(0.05, 0.05, 0.07, 0.95);
    }
    return;
  }

  vec2 c = (vUv - 0.5) * 2.0;
  float radial = clamp(1.0 - dot(c, c) * 0.24, 0.62, 1.06);
  float topSheen = (1.0 - vUv.y) * 0.12;
  vec3 col = vColor * radial + vec3(topSheen * 0.5);

  if (vSelected > 0.5) {
    col = mix(col, vec3(1.0), 0.18);
    if (border < 2.1) {
      col = uLightMode > 0.5 ? vec3(0.08, 0.09, 0.12) : vec3(1.0);
    }
  }
  fragColor = vec4(col, 0.95);
}
`;

function compileShader(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader {
  const s = gl.createShader(type)!;
  gl.shaderSource(s, src);
  gl.compileShader(s);
  if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
    throw new Error(gl.getShaderInfoLog(s) || "shader compile error");
  }
  return s;
}

export function TreemapWebGL({
  hasScan,
  scanVersion,
  rootId,
  selectedId,
  extFilter,
  maxDepth,
  onSelect,
  onZoom,
  onContextMenu,
  onDimensionsChange,
}: TreemapWebGLProps) {
  const { t } = useI18n();
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const tooltipElRef = useRef<HTMLDivElement>(null);
  const tooltipTitleRef = useRef<HTMLDivElement>(null);
  const tooltipMetaRef = useRef<HTMLDivElement>(null);

  const rectsRef = useRef<RectEntry[]>([]);
  const gpuDataRef = useRef<Float32Array>(new Float32Array(0));
  const nodeIndexMapRef = useRef<Map<number, number>>(new Map());
  const infoCacheRef = useRef<Map<number, EntryDto>>(new Map());
  const hoverIdRef = useRef<number | null>(null);
  const selectedIdRef = useRef<number | null>(selectedId);
  const mouseRafRef = useRef<number>(0);
  const morphRafRef = useRef<number>(0);
  const lastMouseRef = useRef<{ x: number; y: number } | null>(null);

  const glStateRef = useRef<{
    gl: WebGL2RenderingContext;
    program: WebGLProgram;
    vao: WebGLVertexArrayObject;
    instanceBuf: WebGLBuffer;
    uRes: WebGLUniformLocation | null;
    uLight: WebGLUniformLocation | null;
    gpuCap: number;
  } | null>(null);

  const [size, setSize] = useState({ w: 800, h: 280 });
  const [isLight, setIsLight] = useState(() => getThemeById(getStoredTheme()).kind === "light");
  const isLightRef = useRef(isLight);
  isLightRef.current = isLight;
  selectedIdRef.current = selectedId;

  useEffect(() => {
    const onTheme = (ev: Event) => {
      const next = (ev as CustomEvent<ThemeOption>).detail;
      if (next) setIsLight(next.kind === "light");
    };
    window.addEventListener("luciddisk-theme-change", onTheme);
    return () => window.removeEventListener("luciddisk-theme-change", onTheme);
  }, []);

  // Observe container resize smoothly (rAF batched).
  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    let raf = 0;
    const ro = new ResizeObserver((entries) => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        for (const ent of entries) {
          const w = Math.max(100, Math.floor(ent.contentRect.width));
          const h = Math.max(100, Math.floor(ent.contentRect.height));
          setSize((prev) => (prev.w === w && prev.h === h ? prev : { w, h }));
          onDimensionsChange?.(w, h);
        }
      });
    });
    ro.observe(el);
    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
    };
  }, [onDimensionsChange]);

  // Fast GPU render using already-packed Float32Array (zero allocations during hover).
  const renderCurrentBuffer = (w: number, h: number) => {
    const state = glStateRef.current;
    const canvas = canvasRef.current;
    if (!state || !canvas) return;
    const { gl, program, vao, instanceBuf, uRes, uLight } = state;

    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const targetW = Math.floor(w * dpr);
    const targetH = Math.floor(h * dpr);
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }

    gl.viewport(0, 0, canvas.width, canvas.height);
    if (isLightRef.current) {
      gl.clearColor(0.965, 0.969, 0.976, 1.0);
    } else {
      gl.clearColor(0.058, 0.058, 0.071, 1.0);
    }
    gl.clear(gl.COLOR_BUFFER_BIT);

    const count = rectsRef.current.length;
    if (count === 0) return;

    gl.useProgram(program);
    gl.uniform2f(uRes, w, h);
    gl.uniform1f(uLight, isLightRef.current ? 1.0 : 0.0);
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, instanceBuf);
    gl.drawArraysInstanced(gl.TRIANGLES, 0, 6, count);
    gl.bindVertexArray(null);
  };

  // Upload full buffer (used when layout morphs or new snapshot arrives).
  const uploadFull = (data: Float32Array, count: number, w: number, h: number) => {
    const state = glStateRef.current;
    if (!state) return;
    const { gl, instanceBuf } = state;
    gl.bindBuffer(gl.ARRAY_BUFFER, instanceBuf);
    if (data.byteLength > state.gpuCap) {
      state.gpuCap = Math.max(data.byteLength * 2, 65536);
      gl.bufferData(gl.ARRAY_BUFFER, state.gpuCap, gl.DYNAMIC_DRAW);
    }
    if (count > 0) {
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, data);
    }
    renderCurrentBuffer(w, h);
  };

  // O(1) GPU highlight patch — updates ONLY 1 float via `bufferSubData`!
  const patchHighlight = (nodeId: number | null, active: boolean) => {
    const state = glStateRef.current;
    if (!state || nodeId === null) return;
    const idx = nodeIndexMapRef.current.get(nodeId);
    if (idx === undefined) return;
    const data = gpuDataRef.current;
    const offset = idx * 8 + 7;
    if (offset >= data.length) return;
    const nextVal = active || nodeId === selectedIdRef.current ? 1 : 0;
    if (data[offset] === nextVal) return;
    data[offset] = nextVal;
    const { gl, instanceBuf } = state;
    gl.bindBuffer(gl.ARRAY_BUFFER, instanceBuf);
    gl.bufferSubData(gl.ARRAY_BUFFER, offset * 4, data.subarray(offset, offset + 1));
  };

  // Initialize WebGL2 pipeline once.
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const gl = canvas.getContext("webgl2", { antialias: false, preserveDrawingBuffer: true });
    if (!gl) return;

    const vs = compileShader(gl, gl.VERTEX_SHADER, VERT_SRC);
    const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAG_SRC);
    const program = gl.createProgram()!;
    gl.attachShader(program, vs);
    gl.attachShader(program, fs);
    gl.linkProgram(program);

    const vao = gl.createVertexArray()!;
    gl.bindVertexArray(vao);

    const quadData = new Float32Array([0, 0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 1]);
    const quadBuf = gl.createBuffer()!;
    gl.bindBuffer(gl.ARRAY_BUFFER, quadBuf);
    gl.bufferData(gl.ARRAY_BUFFER, quadData, gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);

    const instanceBuf = gl.createBuffer()!;
    gl.bindBuffer(gl.ARRAY_BUFFER, instanceBuf);
    const initialCap = 128 * 1024;
    gl.bufferData(gl.ARRAY_BUFFER, initialCap, gl.DYNAMIC_DRAW);
    const stride = 8 * 4;
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 4, gl.FLOAT, false, stride, 0);
    gl.vertexAttribDivisor(1, 1);

    gl.enableVertexAttribArray(2);
    gl.vertexAttribPointer(2, 3, gl.FLOAT, false, stride, 4 * 4);
    gl.vertexAttribDivisor(2, 1);

    gl.enableVertexAttribArray(3);
    gl.vertexAttribPointer(3, 1, gl.FLOAT, false, stride, 7 * 4);
    gl.vertexAttribDivisor(3, 1);

    gl.bindVertexArray(null);
    glStateRef.current = {
      gl,
      program,
      vao,
      instanceBuf,
      uRes: gl.getUniformLocation(program, "uResolution"),
      uLight: gl.getUniformLocation(program, "uLightMode"),
      gpuCap: initialCap,
    };

    return () => {
      cancelAnimationFrame(morphRafRef.current);
      cancelAnimationFrame(mouseRafRef.current);
      gl.deleteProgram(program);
      gl.deleteShader(vs);
      gl.deleteShader(fs);
      gl.deleteBuffer(quadBuf);
      gl.deleteBuffer(instanceBuf);
      gl.deleteVertexArray(vao);
      glStateRef.current = null;
    };
  }, []);

  // Fetch zero-JSON binary buffer and smoothly morph rects from previous positions.
  useEffect(() => {
    infoCacheRef.current.clear();
    if (!hasScan) {
      rectsRef.current = [];
      gpuDataRef.current = new Float32Array(0);
      nodeIndexMapRef.current.clear();
      renderCurrentBuffer(size.w, size.h);
      return;
    }

    let cancelled = false;
    void invoke<ArrayBuffer>("get_treemap_binary", {
      rootId,
      width: size.w,
      height: size.h,
      maxDepth,
      extFilter,
    })
      .then((buf) => {
        if (cancelled) return;
        const view = new DataView(buf);
        const count = view.getUint32(0, true);
        const next: RectEntry[] = new Array(count);
        const nextMap = new Map<number, number>();
        let offset = 16;
        for (let i = 0; i < count; i++) {
          const nodeId = view.getUint32(offset + 20, true);
          next[i] = {
            x: view.getFloat32(offset, true),
            y: view.getFloat32(offset + 4, true),
            w: view.getFloat32(offset + 8, true),
            h: view.getFloat32(offset + 12, true),
            color: view.getUint32(offset + 16, true),
            nodeId,
            depth: view.getUint32(offset + 24, true),
          };
          nextMap.set(nodeId, i);
          offset += 28;
        }

        // Lookup table of previous positions for silky live-morph transitions.
        const prevById = new Map<number, RectEntry>();
        const prevRects = rectsRef.current;
        if (prevRects.length > 0 && prevRects.length < 15_000) {
          for (let i = 0; i < prevRects.length; i++) {
            prevById.set(prevRects[i].nodeId, prevRects[i]);
          }
        }

        rectsRef.current = next;
        nodeIndexMapRef.current = nextMap;
        const data = new Float32Array(count * 8);
        gpuDataRef.current = data;

        const hasMorph = prevById.size > 0 && count > 0;
        const fillFrame = (t: number) => {
          // Cubic ease-out
          const e = 1 - Math.pow(1 - t, 3);
          for (let i = 0; i < count; i++) {
            const r = next[i];
            const p = hasMorph && t < 1 ? prevById.get(r.nodeId) : undefined;
            const o = i * 8;
            if (p) {
              data[o] = p.x + (r.x - p.x) * e;
              data[o + 1] = p.y + (r.y - p.y) * e;
              data[o + 2] = p.w + (r.w - p.w) * e;
              data[o + 3] = p.h + (r.h - p.h) * e;
            } else {
              data[o] = r.x;
              data[o + 1] = r.y;
              data[o + 2] = r.w;
              data[o + 3] = r.h;
            }
            data[o + 4] = ((r.color >> 16) & 0xff) / 255;
            data[o + 5] = ((r.color >> 8) & 0xff) / 255;
            data[o + 6] = (r.color & 0xff) / 255;
            data[o + 7] =
              r.nodeId === selectedIdRef.current || r.nodeId === hoverIdRef.current ? 1 : 0;
          }
          uploadFull(data, count, size.w, size.h);
        };

        cancelAnimationFrame(morphRafRef.current);
        if (!hasMorph) {
          fillFrame(1);
          return;
        }

        const t0 = performance.now();
        const DUR = 200;
        const step = (now: number) => {
          if (cancelled) return;
          const p = Math.min(1, (now - t0) / DUR);
          fillFrame(p);
          if (p < 1) {
            morphRafRef.current = requestAnimationFrame(step);
          }
        };
        morphRafRef.current = requestAnimationFrame(step);
      })
      .catch(() => {});

    return () => {
      cancelled = true;
    };
  }, [hasScan, scanVersion, rootId, size.w, size.h, maxDepth, extFilter]);

  // Redraw instantaneously when theme or selection changes (O(1) patch, zero IPC!).
  useEffect(() => {
    const data = gpuDataRef.current;
    const rects = rectsRef.current;
    for (let i = 0; i < rects.length; i++) {
      const id = rects[i].nodeId;
      data[i * 8 + 7] = id === selectedId || id === hoverIdRef.current ? 1 : 0;
    }
    uploadFull(data, rects.length, size.w, size.h);
  }, [selectedId, isLight]);

  const hitTest = (x: number, y: number): RectEntry | null => {
    const rects = rectsRef.current;
    for (let i = rects.length - 1; i >= 0; i--) {
      const r = rects[i];
      if (x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h) {
        return r;
      }
    }
    return null;
  };

  const applyTooltipInfo = (info: EntryDto, tx: number, ty: number) => {
    const el = tooltipElRef.current;
    if (!el) return;
    if (tooltipTitleRef.current) tooltipTitleRef.current.textContent = info.name;
    if (tooltipMetaRef.current) {
      tooltipMetaRef.current.textContent = `${t("tree.allocated")}: ${formatBytes(
        info.allocated_size
      )}  ·  ${t("tree.logical")}: ${formatBytes(info.logical_size)}`;
    }
    el.style.transform = `translate3d(${tx}px, ${ty}px, 0)`;
    el.style.opacity = "1";
  };

  const hideTooltip = () => {
    if (tooltipElRef.current) tooltipElRef.current.style.opacity = "0";
  };

  const handleMouseMove = (e: React.MouseEvent<HTMLCanvasElement>) => {
    lastMouseRef.current = { x: e.clientX, y: e.clientY };
    if (mouseRafRef.current) return;
    mouseRafRef.current = requestAnimationFrame(() => {
      mouseRafRef.current = 0;
      const pt = lastMouseRef.current;
      const canvas = canvasRef.current;
      if (!pt || !canvas) return;
      const box = canvas.getBoundingClientRect();
      const x = pt.x - box.left;
      const y = pt.y - box.top;
      const hit = hitTest(x, y);

      if (!hit) {
        if (hoverIdRef.current !== null) {
          const prev = hoverIdRef.current;
          hoverIdRef.current = null;
          patchHighlight(prev, false);
          renderCurrentBuffer(size.w, size.h);
        }
        hideTooltip();
        return;
      }

      const tx = Math.min(size.w - 300, Math.max(8, x + 14));
      const ty = Math.max(8, y - 54);

      if (hit.nodeId !== hoverIdRef.current) {
        const prev = hoverIdRef.current;
        hoverIdRef.current = hit.nodeId;
        patchHighlight(prev, false);
        patchHighlight(hit.nodeId, true);
        renderCurrentBuffer(size.w, size.h);

        const cached = infoCacheRef.current.get(hit.nodeId);
        if (cached) {
          applyTooltipInfo(cached, tx, ty);
        } else {
          const targetId = hit.nodeId;
          void invoke<EntryDto>("get_node_info", { nodeId: targetId })
            .then((info) => {
              infoCacheRef.current.set(targetId, info);
              if (hoverIdRef.current === targetId) {
                applyTooltipInfo(info, tx, ty);
              }
            })
            .catch(() => {});
        }
      } else if (tooltipElRef.current) {
        tooltipElRef.current.style.transform = `translate3d(${tx}px, ${ty}px, 0)`;
      }
    });
  };

  return (
    <div ref={containerRef} className="relative w-full h-full bg-[#0f0f12] overflow-hidden">
      <canvas
        ref={canvasRef}
        className="w-full h-full block cursor-crosshair will-change-transform"
        onMouseMove={handleMouseMove}
        onMouseLeave={() => {
          const prev = hoverIdRef.current;
          hoverIdRef.current = null;
          if (prev !== null) {
            patchHighlight(prev, false);
            renderCurrentBuffer(size.w, size.h);
          }
          hideTooltip();
        }}
        onClick={(e) => {
          const box = canvasRef.current?.getBoundingClientRect();
          if (!box) return;
          const hit = hitTest(e.clientX - box.left, e.clientY - box.top);
          if (hit) onSelect(hit.nodeId);
        }}
        onDoubleClick={(e) => {
          const box = canvasRef.current?.getBoundingClientRect();
          if (!box) return;
          const hit = hitTest(e.clientX - box.left, e.clientY - box.top);
          if (hit) onZoom(hit.nodeId);
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          const box = canvasRef.current?.getBoundingClientRect();
          if (!box || !onContextMenu) return;
          const hit = hitTest(e.clientX - box.left, e.clientY - box.top);
          if (hit) {
            hideTooltip();
            onContextMenu(e, hit.nodeId);
          }
        }}
      />

      {!hasScan && (
        <div className="absolute inset-0 flex items-center justify-center text-xs text-zinc-600 pointer-events-none select-none">
          {t("treemap.empty")}
        </div>
      )}

      {/* Zero-re-render DOM-positioned tooltip */}
      <div
        ref={tooltipElRef}
        style={{ opacity: 0, transform: "translate3d(-999px, -999px, 0)" }}
        className="absolute left-0 top-0 z-20 pointer-events-none max-w-[300px] px-2.5 py-2 rounded-lg bg-[#141418] border border-white/10 shadow-xl text-[11px] transition-opacity duration-100 will-change-transform"
      >
        <div ref={tooltipTitleRef} className="font-medium text-white truncate" />
        <div ref={tooltipMetaRef} className="mt-0.5 text-zinc-400 font-sans tabular-nums" />
      </div>
    </div>
  );
}
