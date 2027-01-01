import * as T from "three";
import type { CampusBuildingSpec, ArtNpcPlacement } from "../../../../contracts/types";
import { makeWalker, type Dress } from "../../Avatar";
import { limitHighlights } from "./materials";

const wardrobe: Record<string, Dress> = {
  professor: {
    fabric: "#324762",
    bottom: "#283445",
    accent: "#899baa",
    age: "Senior",
    jacket: "Overcoat",
    glasses: "Square",
  },
  student: { fabric: "#587978", bottom: "#304154", accent: "#bdb39d", bag: "Rucksack" },
  "eecs-birch": { fabric: "#ae846c", bottom: "#405268", hair: "Bob", accent: "#e0c7a6", bag: "Satchel" },
  fieldnotes: { fabric: "#77898c", bottom: "#414b58", glasses: "Round", accent: "#d8bd98" },
  indigo: { fabric: "#536b91", bottom: "#363945", accent: "#beb7ac", glasses: "Square" },
  linen: { fabric: "#b0aaa0", bottom: "#3a455a", accent: "#82594b", hair: "Long" },
  engineer: { fabric: "#526173", bottom: "#303643", accent: "#96b8bc", glasses: "Round" },
  mentor: { fabric: "#635a67", bottom: "#39394b", accent: "#b1a294", jacket: "Trench", hair: "Bun" },
};

export function makeArtNpc(placement: ArtNpcPlacement, spec: CampusBuildingSpec) {
  const { id, role, styleKey, position, yaw } = placement;
  const dress = { ...(wardrobe[styleKey ?? role] ?? wardrobe[role]) };
  const senior = role !== "student";
  const lab = (spec.templateId === "observation-lab" && spec.id !== "dept-psy") || spec.id === "dept-photonics-semi";
  if (lab) Object.assign(dress, { fabric: senior ? "#f3f5ef" : "#dae7eb", jacket: "Overcoat", bag: undefined });
  else if (spec.templateId === "engineering-lab")
    Object.assign(dress, { fabric: senior ? "#424950" : "#a18b6a", jacket: undefined, bag: undefined });
  else if (spec.college === "social-science")
    Object.assign(dress, { fabric: senior ? "#24364d" : "#485362", jacket: "Overcoat" });
  else if (spec.college === "humanities" || spec.id === "dept-math" || spec.id === "central-library")
    Object.assign(dress, {
      fabric: senior ? "#89644d" : styleKey === "indigo" ? "#596978" : "#b39a7a",
      jacket: senior ? "Trench" : undefined,
    });
  dress.accent = spec.visualDiff.accentHex;
  const walker = makeWalker(styleKey === "echo", styleKey === "echo" ? {} : dress);
  const group = new T.Group();
  group.userData = { artNpc: true, npcId: id };
  group.name = placement.name;
  group.position.fromArray(position);
  group.rotation.y = yaw;
  const body = walker.body;
  const greetingArm =
    styleKey === "echo"
      ? body.children.find((part) => part instanceof T.Group && part.position.y > 1 && part.position.x > 0)
      : undefined;
  if (greetingArm) greetingArm.rotation.x = -0.42;
  let notebook: T.Mesh<T.BoxGeometry, T.MeshStandardMaterial> | undefined;
  // Pivot only the upper body about the hips, leaving boots and shadow on the floor.
  if (styleKey === "fieldnotes") {
    const torso = new T.Group();
    torso.position.y = 0.98;
    for (const part of [...body.children]) {
      if (part instanceof T.Group) {
        if (part.position.y < 1) continue;
        part.rotation.x = -0.88;
        part.rotation.z = -Math.sign(part.position.x) * 0.21;
      } else if (part instanceof T.Mesh && part.geometry instanceof T.PlaneGeometry) continue;
      part.position.y -= torso.position.y;
      torso.add(part);
    }
    notebook = new T.Mesh(new T.BoxGeometry(0.34, 0.035, 0.25), new T.MeshStandardMaterial({ color: 0xe4d4b4 }));
    notebook.position.set(0, 0.29, 0.42);
    notebook.rotation.x = 1;
    torso.add(notebook);
    torso.rotation.x = 0.37;
    body.add(torso);
  }
  const fabrics = new Set<T.Material>();
  body.traverse((o) => {
    if (!(o instanceof T.Mesh)) return;
    if (o.material instanceof T.MeshStandardMaterial) fabrics.add(o.material);
    if (o.geometry instanceof T.PlaneGeometry) {
      o.scale.setScalar(0.67);
      o.position.y = 0.019;
    }
  });
  fabrics.forEach(limitHighlights);
  // Measure the baked boots before placing the avatar. Its shadow sits above the soles.
  const bounds = new T.Box3().setFromObject(body, true);
  const height = role === "professor" ? 1.78 : role === "student" ? 1.69 : 1.75;
  const scale = height / (bounds.max.y - bounds.min.y);
  body.scale.setScalar(scale);
  body.position.y = -bounds.min.y * body.scale.y;
  group.add(body);
  const phase = [...id].reduce((v, ch) => (v * 31 + ch.charCodeAt(0)) % 997, 0);
  function update(t: number) {
    if (greetingArm) greetingArm.rotation.z = 2.18 + 0.16 * Math.sin(t * 3.2);
    body.scale.y = scale * (1 + 0.0022 * Math.sin(t * 1.6 + phase));
    body.position.y = -bounds.min.y * body.scale.y;
    group.rotation.y = yaw + 0.012 * Math.sin(t * 0.72 + phase);
  }
  function dispose() {
    notebook?.geometry.dispose();
    notebook?.material.dispose();
    walker.dispose();
  }
  return { group, update, dispose };
}
