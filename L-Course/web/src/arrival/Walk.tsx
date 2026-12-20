import { useEffect, useRef } from "react";
import * as T from "three";
import type { Cast, Look } from "./cast";

type Props = {
  cast: Cast;
  looks: [Look, Look];
  enter: () => void;
  paused: boolean;
  onMove: (m: boolean) => void;
  onError: () => void;
};
const focal = 900;
const eye = (398 * 1.8) / 562;
function floor(x: number, y: number) {
  const depth = (focal * eye) / (y - 412);
  return new T.Vector3(((x - 720) * depth) / focal, 0, -depth);
}
const spots = [floor(395, 789), floor(967, 767)];
const facing = [2.86, 2.24];
// The top of the warm steps lies beyond the first tread at y=515.
const door = floor(720, 493);
const stepZ = floor(720, 515).z;
const halfDoor = (110 * -stepZ) / focal;
const movement = new Set([
  "KeyW",
  "KeyA",
  "KeyS",
  "KeyD",
  "ArrowUp",
  "ArrowLeft",
  "ArrowDown",
  "ArrowRight",
]);

export default function Walk(props: Props) {
  const mount = useRef<HTMLDivElement>(null);
  const latest = useRef(props);
  latest.current = props;
  const stop = useRef<() => void>(() => {});
  const looksKey = JSON.stringify(props.looks);
  useEffect(() => {
    if (props.paused) stop.current();
  }, [props.paused]);
  useEffect(() => {
    const host = mount.current!;
    let renderer: T.WebGLRenderer;
    try {
      renderer = new T.WebGLRenderer({ alpha: true, antialias: true });
    } catch {
      latest.current.onError();
      return;
    }
    const scene = new T.Scene();
    const camera = new T.PerspectiveCamera(
      (2 * Math.atan(450 / focal) * 180) / Math.PI,
      1.6,
      0.04,
      50,
    );
    camera.position.y = eye;
    camera.setViewOffset(1440, 900, 0, 38, 1440, 900);
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    host.appendChild(renderer.domElement);
    const actors = latest.current.looks.map((look, i) =>
      props.cast.make(look, i === 1),
    );
    scene.add(new T.HemisphereLight(0xd7ecff, 0x627483, 1.55));
    for (const [color, power, x, y, z] of [
      [0xffc89b, 2, -3, 5, -5],
      [0x64eaff, 2.5, 4, 3, -3],
      [0xc3d9eb, 1, -2, 4, 3],
    ]) {
      const lamp = new T.DirectionalLight(color, power);
      lamp.position.set(x, y, z);
      scene.add(lamp);
    }
    const stamp = document.createElement("canvas");
    stamp.width = stamp.height = 64;
    const ctx = stamp.getContext("2d")!;
    const gradient = ctx.createRadialGradient(32, 32, 0, 32, 32, 32);
    gradient.addColorStop(0, "rgba(0,0,0,.98)");
    gradient.addColorStop(0.45, "rgba(0,0,0,.75)");
    gradient.addColorStop(1, "rgba(0,0,0,0)");
    ctx.fillStyle = gradient;
    ctx.fillRect(0, 0, 64, 64);
    const texture = new T.CanvasTexture(stamp);
    const shadowMaterial = new T.MeshBasicMaterial({
      map: texture,
      transparent: true,
      depthWrite: false,
    });
    texture.colorSpace = T.SRGBColorSpace;
    const plane = new T.PlaneGeometry(0.92, 0.72);
    const shadows = actors.map(({ root, pose }, i) => {
      root.position.copy(spots[i]);
      root.rotation.y = facing[i];
      if (i === 1) root.scale.multiplyScalar(0.918);
      pose(i + 0.45, false);
      const shade = new T.Mesh(plane, shadowMaterial);
      shade.rotation.x = -Math.PI / 2;
      shade.position.copy(root.position);
      scene.add(root, shade);
      return shade;
    });
    const keys = new Set<string>();
    let target: T.Vector3 | null = null,
      wasMoving = false;
    let frame = 0,
      last = 0,
      phase = 0.45,
      entered = false;
    function clear() {
      keys.clear();
      target = null;
    }
    stop.current = () => {
      clear();
      wake();
    };
    function draw(now: number) {
      frame = 0;
      const dt = Math.min((now - last) / 1000, 0.05);
      last = now;
      const hero = actors[0].root,
        buddy = actors[1].root;
      const dir = new T.Vector3();
      if (!latest.current.paused && !entered) {
        if (target) dir.subVectors(target, hero.position);
        else {
          dir.x =
            Number(keys.has("KeyD") || keys.has("ArrowRight")) -
            Number(keys.has("KeyA") || keys.has("ArrowLeft"));
          dir.z =
            Number(keys.has("KeyS") || keys.has("ArrowDown")) -
            Number(keys.has("KeyW") || keys.has("ArrowUp"));
        }
      }
      const step = Math.min(3.8 * dt, target ? dir.length() : Infinity);
      const walking = dir.lengthSq() > 0.0001;
      if (walking !== wasMoving) {
        wasMoving = walking;
        latest.current.onMove(walking);
      }
      if (walking) {
        dir.normalize();
        hero.position.addScaledVector(dir, step);
        hero.position.z = T.MathUtils.clamp(hero.position.z, door.z, -2.64);
        const edge = -hero.position.z * 0.7;
        hero.position.x = T.MathUtils.clamp(hero.position.x, -edge, edge);
        if (Math.abs(hero.position.x) > halfDoor)
          hero.position.z = Math.max(stepZ, hero.position.z);
        hero.rotation.y +=
          Math.atan2(
            Math.sin(Math.atan2(dir.x, dir.z) - hero.rotation.y),
            Math.cos(Math.atan2(dir.x, dir.z) - hero.rotation.y),
          ) * Math.min(1, dt * 10);
        if (target && hero.position.distanceToSquared(target) < 0.001)
          target = null;
        phase += dt * 10;
        const follow = hero.position.clone();
        follow.z = Math.min(-2.95, follow.z + 0.47);
        const side = hero.position.x > 0.65 ? -1 : 1;
        follow.x += side;
        const trail = follow.sub(buddy.position);
        buddy.position.addScaledVector(trail, Math.min(1, dt * 2));
        buddy.rotation.y = Math.atan2(trail.x, trail.z);
        if (
          hero.position.z <= door.z + 0.03 &&
          Math.abs(hero.position.x) <= halfDoor
        ) {
          entered = true;
          clear();
          latest.current.enter();
        }
      }
      actors.forEach(({ root, pose }, i) => {
        pose(phase + i * 0.8, walking);
        shadows[i].position.copy(root.position);
      });
      renderer.render(scene, camera);
      if (
        !entered &&
        !latest.current.paused &&
        (keys.size || target || walking)
      )
        frame = requestAnimationFrame(draw);
    }
    function wake() {
      if (!frame) {
        last = performance.now() - 16;
        frame = requestAnimationFrame(draw);
      }
    }
    function lost(event: Event) {
      event.preventDefault();
      clear();
      latest.current.onError();
    }
    renderer.domElement.addEventListener("webglcontextlost", lost);
    function key(e: KeyboardEvent) {
      if (
        latest.current.paused ||
        !movement.has(e.code) ||
        e.ctrlKey ||
        e.metaKey ||
        e.altKey
      )
        return;
      e.preventDefault();
      if (e.type === "keydown") {
        keys.add(e.code);
        target = null;
      } else keys.delete(e.code);
      wake();
    }
    function point(e: PointerEvent) {
      if (latest.current.paused || e.button !== 0) return;
      const box = host.getBoundingClientRect();
      const x = ((e.clientX - box.left) * 1440) / box.width,
        y = ((e.clientY - box.top) * 900) / box.height;
      if (x >= 610 && x <= 830 && y >= 315 && y <= 535) target = door.clone();
      else if (y >= 515)
        target = floor(T.MathUtils.clamp(x, 95, 1345), Math.min(y, 842));
      else return;
      keys.clear();
      wake();
    }
    function resize() {
      renderer.setSize(host.clientWidth, host.clientHeight, false);
      wake();
    }
    const observer = new ResizeObserver(resize);
    observer.observe(host);
    resize();
    host.dataset.ready = "true";
    host.addEventListener("pointerdown", point);
    window.addEventListener("keydown", key);
    window.addEventListener("keyup", key);
    window.addEventListener("blur", clear);
    document.addEventListener("visibilitychange", clear);
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
      host.removeEventListener("pointerdown", point);
      window.removeEventListener("keydown", key);
      window.removeEventListener("keyup", key);
      window.removeEventListener("blur", clear);
      document.removeEventListener("visibilitychange", clear);
      actors.forEach(({ root, dispose }, i) => {
        spots[i].copy(root.position);
        facing[i] = root.rotation.y;
        dispose();
      });
      texture.dispose();
      shadowMaterial.dispose();
      plane.dispose();
      renderer.domElement.removeEventListener("webglcontextlost", lost);
      renderer.dispose();
      renderer.forceContextLoss();
      renderer.domElement.remove();
      delete host.dataset.ready;
    };
  }, [props.cast, looksKey]);
  return <div className="street-cast" ref={mount} />;
}
