import { useEffect, useState } from "react";
import * as THREE from "three";
import { loadCast } from "../arrival/cast";
import { DATACENTER_NPCS } from "./k8sMasteryData";
import { ROBOTICS_NPCS } from "./roboticsMasteryData";

const portraitCache = new Map<string, string>();
let renderQueue: Promise<void> = Promise.resolve();

function buildProfessorAppearance(professorId: string, accentHex: string) {
  const npc = [...DATACENTER_NPCS, ...ROBOTICS_NPCS].find((n) => n.id === `master-${professorId}`);
  return {
    gender: "Man",
    height: 182,
    age: "Adult",
    jacket: "Bomber",
    hair: "Undercut",
    fabric: "#463e64",
    bag: "None",
    hand: "Free",
    ...npc?.appearance,
    accent: accentHex,
  };
}

async function capturePortraitDataUrl(professorId: string, accentHex: string): Promise<string | null> {
  const cacheKey = `${professorId}:${accentHex}`;
  const cached = portraitCache.get(cacheKey);
  if (cached) return cached;

  let result: string | null = null;
  renderQueue = renderQueue.then(async () => {
    const again = portraitCache.get(cacheKey);
    if (again) {
      result = again;
      return;
    }
    try {
      const cast = await loadCast();
      const canvas = document.createElement("canvas");
      canvas.width = 320;
      canvas.height = 320;

      const renderer = new THREE.WebGLRenderer({
        canvas,
        antialias: true,
        alpha: true,
        preserveDrawingBuffer: true,
      });
      renderer.setSize(320, 320, false);
      renderer.setClearColor(0x000000, 0);

      const scene = new THREE.Scene();
      const hemi = new THREE.HemisphereLight(0xf6f8fc, 0x334155, 1.55);
      const key = new THREE.DirectionalLight(0xfff5ea, 1.4);
      key.position.set(1.5, 2.3, 2.6);
      const rim = new THREE.DirectionalLight(new THREE.Color(accentHex), 0.7);
      rim.position.set(-2.0, 1.8, -1.6);
      scene.add(hemi, key, rim);

      const look = cast.restore({ ...cast.restore(null, false), ...buildProfessorAppearance(professorId, accentHex) }, false);
      const handle = cast.make(look, false);
      handle.pose(0, false);
      handle.root.rotation.y = 0.2;
      scene.add(handle.root);

      // Compute exact head/shoulders bounding box so every character height frames cleanly!
      handle.root.updateMatrixWorld(true);
      const box = new THREE.Box3().setFromObject(handle.root);
      const topY = Number.isFinite(box.max.y) ? box.max.y : 1.82;
      const focusY = topY - 0.195;

      const camera = new THREE.PerspectiveCamera(25, 1, 0.1, 20);
      camera.position.set(0.05, focusY + 0.015, 1.08);
      camera.lookAt(0, focusY - 0.025, 0);

      renderer.render(scene, camera);
      const url = canvas.toDataURL("image/png");
      if (url && url.length > 200) {
        portraitCache.set(cacheKey, url);
        result = url;
      }

      handle.root.removeFromParent();
      handle.dispose();
      renderer.dispose();
    } catch {
      result = null;
    }
  });
  await renderQueue;
  return result;
}

interface ProfessorPortrait3DProps {
  professorId: string;
  name: string;
  initials: string;
  accentHex: string;
  listening?: boolean;
  speaking?: boolean;
}

export function ProfessorPortrait3D({
  professorId,
  name,
  initials,
  accentHex,
  listening = false,
  speaking = false,
}: ProfessorPortrait3DProps) {
  const [src, setSrc] = useState<string | null>(() => portraitCache.get(`${professorId}:${accentHex}`) ?? null);

  useEffect(() => {
    let alive = true;
    const cached = portraitCache.get(`${professorId}:${accentHex}`);
    if (cached) {
      setSrc(cached);
      return;
    }
    void capturePortraitDataUrl(professorId, accentHex).then((url) => {
      if (alive && url) setSrc(url);
    });
    return () => {
      alive = false;
    };
  }, [professorId, accentHex]);

  return (
    <div
      className={`zen-prof-portrait${listening ? " listening" : ""}${speaking ? " speaking" : ""}`}
      style={{ "--prof-accent": accentHex } as React.CSSProperties}
      aria-label={`${name} 頭像`}
    >
      {src ? (
        <img src={src} alt={name} className="zen-prof-img" />
      ) : (
        <span className="zen-prof-fallback">{initials}</span>
      )}
    </div>
  );
}
