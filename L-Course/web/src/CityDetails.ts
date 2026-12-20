import * as T from "three";

/** Repeating architectural panels and in-world signboards, generated once per scene. */
export function decorateCity(
  scene: T.Scene,
  light: boolean,
  wall: T.MeshStandardMaterial,
  road: T.MeshStandardMaterial,
  wake: () => void,
) {
  const textures: T.Texture[] = [],
    signs: T.Mesh[] = [];
  function canvasTexture(
    width: number,
    height: number,
    paint: (ctx: CanvasRenderingContext2D) => void,
  ) {
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext("2d");
    if (ctx) paint(ctx);
    const tex = new T.CanvasTexture(canvas);
    tex.colorSpace = T.SRGBColorSpace;
    tex.anisotropy = 2;
    textures.push(tex);
    return tex;
  }
  const wet = canvasTexture(512, 1024, (ctx) => {
    const grad = ctx.createLinearGradient(0, 0, 512, 0);
    grad.addColorStop(0, light ? "#9c9a83" : "#30475b");
    grad.addColorStop(0.29, light ? "#d2cdb4" : "#98a6a5");
    grad.addColorStop(0.48, light ? "#c4bea5" : "#7f8892");
    grad.addColorStop(0.66, light ? "#cacbb8" : "#486373");
    grad.addColorStop(1, light ? "#b1b39f" : "#283f53");
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, 512, 1024);
    // Small horizontal glints break the reflected light across damp pavers.
    let seed = 42;
    const noise = () => {
      seed = (Math.imul(16807, seed) >>> 0) % 2147483647;
      return seed / 2147483647;
    };
    for (let n = 0; n < 5400; n++) {
      ctx.fillStyle = n % 3 ? "rgba(14,31,44,.18)" : "rgba(197,221,223,.19)";
      ctx.fillRect(
        noise() * 512,
        noise() * 1024,
        2 + noise() * 17,
        0.8 + noise() * 2.4,
      );
    }
    ctx.strokeStyle = "#314955";
    ctx.lineWidth = 1.2;
    for (let i = 0; i <= 16; i++) {
      ctx.beginPath();
      ctx.moveTo(0, i * 64);
      ctx.lineTo(512, i * 64);
      ctx.stroke();
      for (let j = 0; j < 5; j++) {
        const x = j * 128 + (i % 2 ? 64 : 0);
        ctx.beginPath();
        ctx.moveTo(x, i * 64);
        ctx.lineTo(x, (i + 1) * 64);
        ctx.stroke();
      }
    }
  });
  wet.wrapS = wet.wrapT = T.RepeatWrapping;
  wet.repeat.set(5, 3);
  road.map = wet;
  road.color.set(light ? 0xe5e4ce : 0x8199aa);
  road.roughness = 0.45;
  road.needsUpdate = true;
  const cladding = canvasTexture(384, 640, (ctx) => {
    ctx.fillStyle = light ? "#c4d5cd" : "#869ba6";
    ctx.fillRect(0, 0, 384, 640);
    for (let row = 0; row < 8; row++)
      for (let col = 0; col < 4; col++) {
        const x = col * 96,
          y = row * 80;
        ctx.fillStyle = light ? "#abc0af" : "#526878";
        ctx.fillRect(x + 3, y + 9, 90, 59);
        ctx.fillStyle = light ? "#738e92" : "#173748";
        ctx.fillRect(x + 10, y + 17, 74, 38);
        ctx.fillStyle = light
          ? "#98bfc6"
          : (row + col * 2) % 5 === 0
            ? "#dcc6a0"
            : "#547f91";
        ctx.fillRect(x + 12, y + 19, 30, 31);
        ctx.fillRect(x + 46, y + 19, 35, 31);
        ctx.fillStyle = "#556875";
        ctx.fillRect(x + 3, y + 57, 90, 5);
        ctx.fillRect(x + 61, y + 65, 29, 9);
      }
  });
  wall.map = cladding;
  wall.color.set(light ? 0xf4ead7 : 0x798b99);
  wall.needsUpdate = true;
  function sign(
    text: string,
    x: number,
    y: number,
    z: number,
    w: number,
    h: number,
    angle: number,
    ink: string,
  ) {
    const tex = canvasTexture(512, 128, (ctx) => {
      ctx.fillStyle = "#101e2b";
      ctx.fillRect(0, 0, 512, 128);
      ctx.fillStyle = ink;
      ctx.fillRect(3, 7, 506, 3);
      ctx.fillRect(3, 117, 506, 3);
      ctx.font = "bold 64px sans-serif";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(text, 256, 66, 464);
    });
    const plane = new T.Mesh(
      new T.PlaneGeometry(w, h),
      new T.MeshBasicMaterial({ map: tex, side: T.DoubleSide }),
    );
    plane.position.set(x, y, z);
    plane.rotation.y = angle;
    scene.add(plane);
    signs.push(plane);
  }
  const poolMap = canvasTexture(128, 128, (ctx) => {
    const g = ctx.createRadialGradient(64, 64, 0, 64, 64, 64);
    g.addColorStop(0, "rgba(255,237,181,.68)");
    g.addColorStop(0.35, "rgba(247,198,160,.25)");
    g.addColorStop(1, "rgba(247,168,150,0)");
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, 128, 128);
  });
  const poolMat = new T.MeshBasicMaterial({
    map: poolMap,
    transparent: true,
    depthWrite: false,
    blending: T.AdditiveBlending,
    opacity: light ? 0.18 : 0.65,
  });
  const pools = new T.InstancedMesh(new T.PlaneGeometry(1, 1), poolMat, 15),
    foot = new T.Object3D();
  foot.rotation.x = -Math.PI / 2;
  let ix = 0;
  for (const side of [-1, 1])
    for (let i = 0; i < 7; i++) {
      foot.position.set(side * 4.1, 0.025, 23 - i * 7.1);
      foot.scale.set(3.8, 4.4, 1);
      foot.updateMatrix();
      pools.setMatrixAt(ix++, foot.matrix);
    }
  foot.position.set(0, 0.03, -14.1);
  foot.scale.set(6.4, 7.3, 1);
  foot.updateMatrix();
  pools.setMatrixAt(ix, foot.matrix);
  scene.add(pools);
  const cablePoints = [];
  for (let i = 0; i < 6; i++) {
    const z = 16 - i * 6,
      y = 7 + (i % 3) * 1.1;
    const curve = new T.QuadraticBezierCurve3(
      new T.Vector3(-6.6, y, z),
      new T.Vector3(0, y - 2, z + 0.4),
      new T.Vector3(6.6, y + 0.8, z + 2.1),
    ).getPoints(16);
    for (let j = 1; j < curve.length; j++)
      cablePoints.push(curve[j - 1], curve[j]);
  }
  const cables = new T.LineSegments(
    new T.BufferGeometry().setFromPoints(cablePoints),
    new T.LineBasicMaterial({ color: light ? 0x526e71 : 0x182632 }),
  );
  scene.add(cables);
  const portalTexture = new T.TextureLoader().load("./assets/room.webp", wake);
  portalTexture.colorSpace = T.SRGBColorSpace;
  textures.push(portalTexture);
  const portal = new T.Mesh(
    new T.PlaneGeometry(4.9, 4.7),
    new T.MeshBasicMaterial({ map: portalTexture, color: 0xffedd4 }),
  );
  portal.position.set(0, 2.35, -19.77);
  scene.add(portal);
  signs.push(portal);
  sign("調  度  塔", 0, 6.55, -16.43, 4.25, 1.05, 0, "#9de6f1");
  for (const [i, label] of [
    "資料港",
    "運算工坊",
    "機房",
    "共學休憩站",
    "手冊書店",
    "時鐘站",
  ].entries()) {
    const side = i % 2 ? 1 : -1;
    sign(
      label,
      side * 5.82,
      3.65,
      16 - i * 5.4,
      2.3,
      0.61,
      -side * Math.PI * 0.45,
      i % 2 ? "#86e2de" : "#f0a7ba",
    );
  }
  return () => {
    pools.geometry.dispose();
    poolMat.dispose();
    cables.geometry.dispose();
    cables.material.dispose();
    for (const sign of signs) {
      sign.geometry.dispose();
      (sign.material as T.Material).dispose();
    }
    textures.forEach((tex) => tex.dispose());
  };
}
