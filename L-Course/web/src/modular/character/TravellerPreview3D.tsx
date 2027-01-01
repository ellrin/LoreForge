import { useEffect, useRef, useState } from "react";
import * as T from "three";
import type { CharacterAppearance } from "./types";
import {
  applyOutfitToAvatar,
  buildCitizenAvatar,
  disposeAvatar,
  loadFace,
  poseAvatar,
} from "./model";

export interface TravellerPreview3DProps {
  appearance: CharacterAppearance;
  characterName?: string;
  className?: string;
  close?: boolean;
  mounted?: boolean;
}

/**
 * Interactive 3D turntable preview of a sculpted LangGame character.
 * Supports drag-to-spin, smooth idle breathing, close-up / full-body framing, and WebGL fallback.
 */
export function TravellerPreview3D({
  appearance,
  characterName = "學員角色",
  className,
  close = false,
  mounted = false,
}: TravellerPreview3DProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const avatarRef = useRef<ReturnType<typeof buildCitizenAvatar> | null>(null);
  const updateCameraRef = useRef<(() => void) | null>(null);
  const appearanceRef = useRef(appearance);
  appearanceRef.current = appearance;
  const closeRef = useRef(close);
  closeRef.current = close;
  const mountedRef = useRef(mounted);
  mountedRef.current = mounted;

  const yawRef = useRef(-0.26);
  const draggingRef = useRef(false);
  const lastXRef = useRef(0);

  const [faceReady, setFaceReady] = useState(false);
  const [webglFailed, setWebglFailed] = useState(false);
  const [dragging, setDragging] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void loadFace()
      .catch(() => {
        // Proceed even if portrait assets fail; stylized fallback head renders cleanly.
      })
      .finally(() => {
        if (!cancelled) setFaceReady(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (!faceReady || webglFailed) return;
    const canvas = canvasRef.current;
    if (!canvas) return;

    let renderer: T.WebGLRenderer | null = null;
    let scene: T.Scene | null = null;
    let avatar: ReturnType<typeof buildCitizenAvatar> | null = null;
    let keyLight: T.DirectionalLight | null = null;
    let observer: ResizeObserver | null = null;
    let rafId = 0;

    try {
      renderer = new T.WebGLRenderer({
        canvas,
        antialias: true,
        alpha: true,
        powerPreference: "high-performance",
      });
      renderer.setPixelRatio(Math.min(Math.max(1.5, window.devicePixelRatio || 1), 2));
      renderer.shadowMap.enabled = true;
      renderer.shadowMap.type = T.PCFShadowMap;

      scene = new T.Scene();
      const camera = new T.OrthographicCamera(-1, 1, 1, -1, 0.1, 12);

      avatar = buildCitizenAvatar({ appearance: appearanceRef.current });
      avatarRef.current = avatar;
      scene.add(avatar.root);

      const hemi = new T.HemisphereLight(0xfff7ff, 0x99b3d1, 1.75);
      scene.add(hemi);

      keyLight = new T.DirectionalLight(0xfff0f8, 2.45);
      keyLight.position.set(-3.0, 3.6, 4.0);
      keyLight.target.position.set(0, 1.28, 0);
      keyLight.castShadow = true;
      Object.assign(keyLight.shadow.camera, {
        near: 1,
        far: 9,
        left: -1.3,
        right: 1.3,
        bottom: -1.3,
        top: 1.3,
      });
      keyLight.shadow.camera.updateProjectionMatrix();
      keyLight.shadow.mapSize.set(512, 512);
      keyLight.shadow.normalBias = 0.003;
      keyLight.shadow.bias = -0.0001;
      scene.add(keyLight, keyLight.target);

      const rim = new T.DirectionalLight(0x4be6ff, 4.0);
      rim.position.set(2.2, 2.1, -3.0);
      scene.add(rim);

      const updateCamera = () => {
        if (!avatar || !renderer) return;
        const w = canvas.clientWidth || 220;
        const h = canvas.clientHeight || 260;
        renderer.setSize(w, h, false);

        const look = avatar.look;
        const size = look.headSize / 100;
        const scale = look.height / (143 + 42 * size);
        const ratio = w / h;
        const hat = look.hat === "Witch";
        const zoom = closeRef.current;
        const riding = mountedRef.current && !zoom && look.ride !== "None";
        const tall = hat || (!riding && look.hand === "Umbrella");
        const span = zoom
          ? Math.max(hat ? 0.93 : 0.68, 0.69 / ratio) * Math.max(0.83, size) * scale
          : riding
            ? scale *
              Math.max(
                2.17 + size * 0.45 + (hat ? 0.4 : 0),
                (look.ride === "Broom" ? 3.38 : 1.32) / ratio,
              )
            : Math.max(((tall ? 2.52 : 2.2) * look.height) / 185, 1.32 / ratio);
        const y = zoom
          ? scale * (avatar.head.position.y + (hat ? 0.27 : 0.176) * size)
          : (look.height / 200) * (tall ? 1.1 : 0.99) + (riding ? 0.19 * scale : 0);

        camera.left = (-span * ratio) / 2;
        camera.right = -camera.left;
        camera.top = span / 2;
        camera.bottom = -camera.top;
        camera.position.set(0, y + (zoom ? 0.08 : 0.38), 4.1);
        camera.lookAt(0, y, 0);
        camera.updateProjectionMatrix();
      };

      const enableShadows = () => {
        if (!avatar) return;
        avatar.root.traverse((part) => {
          if (part instanceof T.Mesh) {
            part.castShadow = true;
            part.receiveShadow = true;
          }
        });
      };

      enableShadows();
      updateCameraRef.current = updateCamera;
      updateCamera();

      observer = new ResizeObserver(() => {
        updateCamera();
      });
      observer.observe(canvas);

      const startTime = performance.now();
      const renderFrame = (now: number) => {
        if (!avatar || !renderer || !scene) return;
        try {
          const elapsed = (now - startTime) * 0.001;
          const riding = mountedRef.current && !closeRef.current && avatar.look.ride !== "None";
          poseAvatar(avatar, 0, riding, elapsed);

          const sway = draggingRef.current ? 0 : Math.sin(elapsed * 0.85) * 0.09;
          avatar.root.rotation.y = yawRef.current + sway;
          avatar.root.position.y = Math.sin(elapsed * 2.1) * 0.012;

          const look = avatar.look;
          if (!riding && look.style === "Cyberpunk" && !closeRef.current && look.hand === "Free") {
            avatar.leftArm.rotation.x = -0.13 + Math.sin(elapsed * 1.9) * 0.025;
            avatar.rightArm.rotation.x = 0.11 - Math.sin(elapsed * 1.9) * 0.025;
            avatar.head.rotation.y = 0.1 + Math.sin(elapsed * 0.7) * 0.04;
            avatar.head.rotation.z = 0.03;
            avatar.rightLeg.rotation.z = 0.045;
          } else {
            avatar.leftArm.rotation.x = Math.sin(elapsed * 1.8) * 0.03;
            avatar.rightArm.rotation.x = -Math.sin(elapsed * 1.8) * 0.03;
            avatar.head.rotation.y = Math.sin(elapsed * 0.7) * 0.04;
          }

          renderer.render(scene, camera);
          rafId = window.requestAnimationFrame(renderFrame);
        } catch {
          rafId = 0;
          setWebglFailed(true);
        }
      };

      rafId = window.requestAnimationFrame(renderFrame);
    } catch {
      setWebglFailed(true);
    }

    return () => {
      if (rafId) window.cancelAnimationFrame(rafId);
      observer?.disconnect();
      updateCameraRef.current = null;
      avatarRef.current = null;
      if (avatar) disposeAvatar(avatar.root);
      if (keyLight) keyLight.shadow.dispose();
      if (scene) scene.clear();
      renderer?.dispose();
    };
  }, [faceReady, webglFailed]);

  useEffect(() => {
    const avatar = avatarRef.current;
    if (!avatar) return;
    applyOutfitToAvatar(avatar, { appearance });
    avatar.root.traverse((part) => {
      if (part instanceof T.Mesh) {
        part.castShadow = true;
        part.receiveShadow = true;
      }
    });
    updateCameraRef.current?.();
  }, [appearance, close, mounted]);

  const initial = (characterName.trim().charAt(0) || "學").toUpperCase();

  if (webglFailed) {
    return (
      <div
        className={`lc-preview-fallback ${className ?? ""}`.trim()}
        aria-label={`${characterName} 角色預覽`}
      >
        <div className="lc-preview-crest">
          <span>{initial}</span>
        </div>
        <span className="lc-preview-tag">{characterName}</span>
      </div>
    );
  }

  return (
    <div className={`lc-preview-stage ${dragging ? "is-dragging" : ""} ${className ?? ""}`.trim()}>
      <div className="lc-preview-floor" aria-hidden="true" />
      <canvas
        ref={canvasRef}
        className="lc-preview-canvas"
        aria-label={`${characterName} 3D 預覽，拖曳可旋轉`}
        onPointerDown={(e) => {
          draggingRef.current = true;
          setDragging(true);
          lastXRef.current = e.clientX;
          e.currentTarget.setPointerCapture(e.pointerId);
        }}
        onPointerMove={(e) => {
          if (!draggingRef.current) return;
          const dx = e.clientX - lastXRef.current;
          yawRef.current += dx * 0.015;
          lastXRef.current = e.clientX;
        }}
        onPointerUp={(e) => {
          draggingRef.current = false;
          setDragging(false);
          if (e.currentTarget.hasPointerCapture(e.pointerId)) {
            e.currentTarget.releasePointerCapture(e.pointerId);
          }
        }}
        onPointerCancel={() => {
          draggingRef.current = false;
          setDragging(false);
        }}
        onLostPointerCapture={() => {
          draggingRef.current = false;
          setDragging(false);
        }}
      />
      <span className="lc-preview-hint" aria-hidden="true">
        拖曳旋轉
      </span>
    </div>
  );
}

export default TravellerPreview3D;
