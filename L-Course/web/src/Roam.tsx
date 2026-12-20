import { useEffect, useRef } from "react";
import * as T from "three";
import { makeWalker } from "./Avatar";
import { decorateCity } from "./CityDetails";

type Props = {
  destination: { x: number; z: number } | null;
  light: boolean;
  onUnavailable: () => void;
  onNear: (value: boolean) => void;
};
export default function Roam({
  destination,
  light,
  onUnavailable,
  onNear,
}: Props) {
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = host.current!;
    let renderer: T.WebGLRenderer;
    try {
      renderer = new T.WebGLRenderer({
        antialias: true,
        alpha: false,
        powerPreference: "low-power",
      });
    } catch {
      onUnavailable();
      return;
    }
    renderer.setPixelRatio(Math.min(devicePixelRatio, 1.6));
    el.append(renderer.domElement);
    const scene = new T.Scene(),
      camera = new T.PerspectiveCamera(48, 1, 0.1, 125);
    const sky = light ? 0xb3dcde : 0x172f40;
    scene.background = new T.Color(sky);
    scene.fog = new T.FogExp2(sky, light ? 0.018 : 0.026);
    const paint = (
      color: T.ColorRepresentation,
      emissive: T.ColorRepresentation = 0x000000,
    ) =>
      new T.MeshStandardMaterial({
        color,
        emissive,
        roughness: 0.64,
        metalness: 0.23,
      });
    const palette = getComputedStyle(document.documentElement);
    const cyan = palette.getPropertyValue("--accent-2").trim() || "#4fd8ff";
    const pink = palette.getPropertyValue("--accent").trim() || "#ff5fa2";
    const materials = {
      road: paint(light ? 0xc5c4b0 : 0x253844),
      wall: paint(light ? 0xe9ddba : 0x303e52),
      frame: paint(light ? 0x9eb6ad : 0x182739),
      cyan: paint(cyan, cyan),
      pink: paint(pink, pink),
      warm: paint(0xffd185, 0xa86619),
      black: paint(0x222735),
    };
    const box = new T.BoxGeometry();
    const cubes = new Map<T.Material, T.Matrix4[]>();
    const temp = new T.Object3D();
    const block = (
      x: number,
      y: number,
      z: number,
      w: number,
      h: number,
      d: number,
      mat: T.Material,
      tilt = 0,
    ) => {
      temp.rotation.z = tilt;
      temp.position.set(x, y, z);
      temp.scale.set(w, h, d);
      temp.updateMatrix();
      if (!cubes.has(mat)) cubes.set(mat, []);
      cubes.get(mat)!.push(temp.matrix.clone());
    };
    block(0, -0.22, 0, 75, 0.4, 94, materials.road);
    // A clear pedestrian axis through parallel blocks ends at the lit tower entrance.
    for (const side of [-1, 1])
      for (let i = 0; i < 11; i++) {
        const z = 30 - i * 6.5,
          h = 6 + ((i * 7 + (side + 1) * 3) % 13);
        const x = side * (8.8 + (i % 2) * 0.4);
        block(x, h / 2, z, 5.5, h, 5.6, materials.wall);
        block(x, h + 0.4, z, 4.6, 0.8, 4.8, materials.frame);
        block(x - side * 2.9, 2.9, z, 1.25, 0.35, 5.9, materials.frame);
        block(
          x - side * 2.83,
          2.1,
          z + 1.7,
          0.14,
          1.4,
          0.48,
          i % 3 ? materials.cyan : materials.pink,
        );
        for (let f = 4; f < h; f += 2)
          for (let j = -1; j <= 1; j++)
            block(
              x - side * 2.76,
              f,
              z + j * 1.7,
              0.08,
              0.45,
              0.86,
              (f + i + j) % 3 ? materials.frame : materials.warm,
            );
        block(
          side * 14,
          9 + (i % 5),
          z - 1,
          5,
          18 + (i % 10),
          6,
          materials.frame,
        );
      }
    for (const side of [-1, 1]) {
      block(side * 2.6, 0.017, 0, 0.07, 0.03, 67, materials.cyan);
      block(side * 4.6, 8, -19, 4, 16, 5, materials.wall);
      block(side * 2.65, 2.55, -16.3, 0.16, 5, 0.3, materials.cyan);
    }
    // Raised curbs, street lighting, service stalls and the overhead tramway.
    for (const side of [-1, 1]) {
      block(side * 6, 0.11, 0, 1.8, 0.22, 76, materials.frame);
      for (let i = 0; i < 7; i++) {
        const z = 23 - i * 7.1;
        block(side * 5.35, 1.96, z, 0.13, 3.9, 0.13, materials.frame);
        block(side * 5.15, 3.9, z, 0.54, 0.16, 0.21, materials.frame);
        block(side * 4.93, 3.8, z, 0.29, 0.045, 0.19, materials.warm);
        block(side * 5.91, 1.04, z - 2, 0.67, 1.88, 1.15, materials.frame);
        block(
          side * 5.566,
          1.28,
          z - 2,
          0.025,
          0.65,
          0.79,
          i % 2 ? materials.pink : materials.cyan,
        );
        block(side * 5.56, 0.56, z - 2, 0.025, 0.13, 0.43, materials.black);
        block(
          side * 5.81,
          2.81,
          z - 0.9,
          1.32,
          0.13,
          2.8,
          i % 2 ? materials.wall : materials.frame,
          side * 0.13,
        );
        for (let v = 0; v < 4; v++)
          block(
            side * 5.527,
            0.75 + v * 0.075,
            z - 2,
            0.03,
            0.02,
            0.6,
            materials.wall,
          );
        block(side * 5.96, 3.85, z - 0.62, 0.4, 0.95, 1.35, materials.frame);
        for (let v = 0; v < 5; v++)
          block(
            side * 5.73,
            3.49 + v * 0.16,
            z - 0.62,
            0.07,
            0.04,
            1.04,
            materials.wall,
          );
        // Far towers silhouette the roofs in bands of different heights.
        const hx = side * (17 + (i % 3) * 2.5),
          ht = 19 + ((i * 11) % 18);
        block(hx, ht * 0.5, z - 13, 4.1, ht, 4.7, materials.wall);
        block(hx, ht + 0.29, z - 13, 3.4, 0.58, 3.7, materials.frame);
      }
    }
    for (let i = -5; i <= 5; i++)
      block(i * 0.68, 0.025, -10, 0.29, 0.025, 1.85, materials.frame);
    for (let j = 0; j < 2; j++) {
      const z = -6 - j * 17;
      block(0, 9.3, z, 34, 0.75, 2.7, materials.frame);
      block(0, 9.92, z + 1.28, 34, 0.3, 0.1, materials.wall);
      for (let x = -14; x < 15; x += 1.8)
        block(x, 9.62, z + 1.31, 0.08, 0.7, 0.1, materials.frame);
      block(0, 9.12, z + 1.37, 31, 0.07, 0.06, materials.cyan);
    }
    block(0, 21, -23, 10, 13, 8, materials.wall);
    block(0, 29, -24, 7.7, 3, 6.4, materials.frame);
    block(0, 32, -23, 0.12, 6, 0.12, materials.cyan);
    block(0, 11, -19, 11.7, 12, 5, materials.wall);
    for (const side of [-1, 1]) {
      block(side * 4.7, 9, -16.35, 1.4, 17, 0.6, materials.frame, -side * 0.14);
      block(
        side * 4.26,
        8.5,
        -16,
        0.085,
        15,
        0.075,
        materials.cyan,
        -side * 0.14,
      );
      block(
        side * 2.75,
        2.55,
        -16.16,
        0.5,
        5.2,
        0.55,
        materials.frame,
        -side * 0.13,
      );
      block(
        side * 2.65,
        2.55,
        -15.84,
        0.11,
        5.2,
        0.1,
        materials.cyan,
        -side * 0.13,
      );
    }
    for (let i = 0; i < 4; i++)
      block(
        0,
        0.065 + i * 0.055,
        -15.55 - i * 0.6,
        5.2,
        0.12 + i * 0.11,
        0.65,
        materials.frame,
      );
    for (let i = 0; i < 3; i++)
      block(0, 4.64, -17.1 - i * 0.95, 4.8, 0.075, 0.18, materials.warm);
    block(0, 5.12, -16.4, 5.5, 0.18, 0.4, materials.cyan);
    block(0, 2.35, -20, 4.9, 4.7, 0.4, materials.warm);
    for (let i = 0; i < 3; i++)
      block(0, 8 + i * 0.55, -16.45, 2.6 - i * 0.55, 0.13, 0.2, materials.cyan);
    for (const [mat, transforms] of cubes) {
      const inst = new T.InstancedMesh(box, mat, transforms.length);
      transforms.forEach((m, i) => inst.setMatrixAt(i, m));
      scene.add(inst);
    }
    let frame = 0,
      last = 0,
      disposed = false;
    const wake = () => {
      if (!frame && !disposed && !document.hidden)
        frame = requestAnimationFrame(draw);
    };
    const clearCity = decorateCity(
      scene,
      light,
      materials.wall,
      materials.road,
      wake,
    );
    const lead = makeWalker(),
      echo = makeWalker(true),
      player = lead.body;
    scene.add(player, echo.body);
    player.position.set(0, 0, 12);
    player.rotation.y = Math.PI;
    echo.body.position.set(1.4, 0, 11.4);
    echo.body.rotation.y = Math.PI;
    scene.add(
      new T.HemisphereLight(
        light ? 0xf8f7dd : 0xbbdaff,
        light ? 0xa2b2a3 : 0x67678c,
        light ? 2.5 : 1.8,
      ),
    );
    const sun = new T.DirectionalLight(light ? 0xfff2c3 : 0x92bfff, 2.4);
    sun.position.set(-7, 13, 9);
    scene.add(sun);
    const target = new T.Vector3(),
      gaze = new T.Vector3(),
      dest = new T.Vector3();
    const resize = () => {
      renderer.setSize(el.clientWidth, el.clientHeight);
      camera.aspect = el.clientWidth / Math.max(1, el.clientHeight);
      camera.updateProjectionMatrix();
      wake();
    };
    const observer = new ResizeObserver(resize);
    observer.observe(el);
    resize();
    const keys = new Set<string>();
    const valid = [
      "w",
      "a",
      "s",
      "d",
      "arrowup",
      "arrowdown",
      "arrowleft",
      "arrowright",
    ];
    if (destination) dest.set(destination.x, 0, destination.z);
    let walking = !!destination,
      wasNear = false;
    const keyDown = (e: KeyboardEvent) => {
      if (
        valid.includes(e.key.toLowerCase()) &&
        !document.querySelector("dialog[open]")
      ) {
        e.preventDefault();
        keys.add(e.key.toLowerCase());
        walking = false;
        wake();
      }
    };
    const keyUp = (e: KeyboardEvent) => keys.delete(e.key.toLowerCase());
    const clear = () => {
      keys.clear();
      walking = false;
      wake();
    };
    const visibility = () => {
      clear();
      if (document.hidden) {
        cancelAnimationFrame(frame);
        frame = 0;
      } else wake();
    };
    const ray = new T.Raycaster(),
      ground = new T.Plane(new T.Vector3(0, 1, 0), 0);
    const point = (e: PointerEvent) => {
      const r = el.getBoundingClientRect();
      ray.setFromCamera(
        new T.Vector2(
          (2 * (e.clientX - r.left)) / r.width - 1,
          1 - (2 * (e.clientY - r.top)) / r.height,
        ),
        camera,
      );
      if (!ray.ray.intersectPlane(ground, dest)) return;
      dest.x = T.MathUtils.clamp(dest.x, -4.8, 4.8);
      dest.z = T.MathUtils.clamp(dest.z, -15, 24);
      walking = true;
      wake();
    };
    camera.position.set(2.4, 4.3, 19);
    const cam = new T.Vector3(),
      follow = new T.Vector3();
    function draw(now: number) {
      frame = 0;
      if (document.hidden || disposed) return;
      const dt = Math.min(0.08, (now - last) / 1000);
      last = now;
      const p = player.position;
      target.set(0, 0, 0);
      if (!document.querySelector("dialog[open]")) {
        target.x =
          Number(keys.has("d") || keys.has("arrowright")) -
          Number(keys.has("a") || keys.has("arrowleft"));
        target.z =
          Number(keys.has("s") || keys.has("arrowdown")) -
          Number(keys.has("w") || keys.has("arrowup"));
        if (walking) {
          target.copy(dest).sub(p);
          if (target.length() < 0.18) {
            walking = false;
            target.set(0, 0, 0);
          }
        }
      }
      if (target.lengthSq() > 0.0001) {
        target.normalize();
        p.addScaledVector(target, dt * 6.2);
        player.rotation.y = Math.atan2(target.x, target.z);
        lead.pose(now * 0.012, true);
      } else lead.pose(0, false);
      p.x = T.MathUtils.clamp(p.x, -4.8, 4.8);
      p.z = T.MathUtils.clamp(p.z, -15, 24);
      follow.set(T.MathUtils.clamp(p.x + 1.45, -4.8, 4.8), 0, p.z + 0.8);
      const partnerMoving =
        echo.body.position.distanceToSquared(follow) > 0.035;
      if (partnerMoving) {
        echo.body.rotation.y = Math.atan2(
          follow.x - echo.body.position.x,
          follow.z - echo.body.position.z,
        );
        echo.body.position.lerp(follow, 1 - Math.exp(-dt * 2.9));
      } else echo.body.rotation.y = player.rotation.y;
      echo.pose(now * 0.012 + 0.9, partnerMoving);
      const near = p.z < -11 && Math.abs(p.x) < 3.3;
      if (near !== wasNear) {
        onNear(near);
        wasNear = near;
      }
      cam.set(p.x * 0.63 + 1.25, 3.45, p.z + 7.35);
      camera.position.lerp(cam, 1 - Math.exp(-dt * 7));
      gaze.set(p.x * 0.8, 2.6, p.z - 2.5);
      camera.lookAt(gaze);
      renderer.render(scene, camera);
      el.dataset.drawCalls = String(renderer.info.render.calls);
      if (
        keys.size ||
        walking ||
        partnerMoving ||
        camera.position.distanceToSquared(cam) > 0.00002
      )
        wake();
    }
    addEventListener("keydown", keyDown);
    addEventListener("keyup", keyUp);
    addEventListener("blur", clear);
    document.addEventListener("visibilitychange", visibility);
    el.addEventListener("pointerdown", point);
    const lost = (e: Event) => {
      e.preventDefault();
      onUnavailable();
    };
    renderer.domElement.addEventListener("webglcontextlost", lost);
    wake();
    return () => {
      disposed = true;
      cancelAnimationFrame(frame);
      observer.disconnect();
      removeEventListener("keydown", keyDown);
      removeEventListener("keyup", keyUp);
      removeEventListener("blur", clear);
      document.removeEventListener("visibilitychange", visibility);
      el.removeEventListener("pointerdown", point);
      renderer.domElement.removeEventListener("webglcontextlost", lost);
      scene.traverse((obj) => {
        if (obj instanceof T.InstancedMesh) obj.dispose();
      });
      clearCity();
      lead.dispose();
      echo.dispose();
      box.dispose();
      Object.values(materials).forEach((m) => m.dispose());
      renderer.dispose();
      renderer.forceContextLoss();
      renderer.domElement.remove();
      onNear(false);
    };
  }, [destination, light, onNear, onUnavailable]);
  return (
    <div
      className="lc-roamcanvas"
      ref={host}
      aria-label="可步行的 3D 街區，使用 WASD 或點地前往調度塔"
    />
  );
}
