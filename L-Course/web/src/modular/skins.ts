import * as THREE from "three";
import type { Surface } from "./look";

/** Surfaces by name. A scene says "metal"; which picture, how large and how shiny is decided here. */
export type SkinName = Surface | "panel" | "slats" | "windows" | "daywindows" | "tiles" | "books";
const SKINS: Record<SkinName, [file: string, metres: number, depth: number, shine: number]> = {
  metal: ["tex-wall-titanium-panel", 2.4, .75, .8],
  glass: ["tex-wall-glass-facade", 3, .5, .45],
  wood: ["tex-interior-floor-warm", 2.6, .8, 1],
  slats: ["tex-equip-acoustic-wall", 2.2, .9, 1],
  wet: ["tex-road-asphalt-wet", 4, .9, .55],
  stone: ["tex-wall-warm-architectural", 3.2, .7, 1.1],
  panel: ["tex-wall-concrete-cyber", 3.4, .8, 1],
  windows: ["tex-facade-cyber-windows", 18, 1, 1],
  daywindows: ["tex-facade-solarpunk-windows", 22, 1, 1],
  books: ["tex-equip-bookshelf", 2.2, 1, 1],
  tiles: ["tex-interior-floor-tech", 2, .8, .8],
};

/** Pictures that are the thing itself, not a grain over the scene's own colour. */
const RAW = new Set(["tex-facade-cyber-windows", "tex-facade-solarpunk-windows", "tex-equip-bookshelf"]);
const TINT: Record<Surface, number | null> = { metal: null, glass: 0x4f86ad, wood: 0x9a6238, wet: 0x35424f, stone: 0xb09c86 };
/** A chosen surface also pulls the scene's colour towards its own. */
export function tinted(base: number, name: Surface, dark: boolean) {
  const tint = TINT[name], color = new THREE.Color(base);
  return tint === null ? color : color.lerp(new THREE.Color(tint).multiplyScalar(dark ? .45 : 1), !dark && name === "wet" ? .06 : dark ? .6 : .4);
}

const pictures = new Map<string, { map: THREE.Texture; gain: THREE.Vector3 }>();
function picture(file: string) {
  let entry = pictures.get(file);
  if (!entry) {
    const gain = new THREE.Vector3(1, 1, 1);
    const map = new THREE.TextureLoader().load(`/art-assets/textures/${file}.png`, (t) => {
      if (RAW.has(file)) return;
      // divide by the picture's own average, so the material keeps the colour the scene gave it
      const c = document.createElement("canvas");
      c.width = c.height = 1;
      const ctx = c.getContext("2d")!;
      ctx.imageSmoothingQuality = "high";
      ctx.drawImage(t.image as HTMLImageElement, 0, 0, 1, 1);
      const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data;
      const mean = new THREE.Color().setRGB(r / 255, g / 255, b / 255, THREE.SRGBColorSpace).toArray();
      gain.fromArray(mean.map((x) => 1 / Math.max(.01, x)));
    }, undefined, () => { /* without the picture the plain colour stays */ });
    map.wrapS = map.wrapT = THREE.RepeatWrapping;
    map.colorSpace = THREE.SRGBColorSpace;
    map.anisotropy = 8;
    pictures.set(file, entry = { map, gain });
  }
  return entry;
}

type Uniforms = { skinMap: { value: THREE.Texture }; skinGain: { value: THREE.Vector3 }; skinSize: { value: number }; skinMix: { value: number } };

/** Lay a surface over a material in metres, whatever size the box is. Calling it again swaps it. */
export function skin<M extends THREE.MeshStandardMaterial | THREE.MeshBasicMaterial>(mat: M, name: SkinName, strength = 1): M {
  const [file, metres, depth, shine] = SKINS[name];
  const { map, gain } = picture(file);
  const u: Uniforms | undefined = mat.userData.skin;
  const base: number = mat.userData.skinRoughness ??= mat instanceof THREE.MeshStandardMaterial ? mat.roughness : 1;
  if (mat instanceof THREE.MeshStandardMaterial) mat.roughness = Math.min(1, base * shine);
  if (u) {
    Object.assign(u.skinMap, { value: map });
    Object.assign(u.skinGain, { value: gain });
    u.skinSize.value = metres;
    u.skinMix.value = depth * strength;
    return mat;
  }
  const uniforms: Uniforms = { skinMap: { value: map }, skinGain: { value: gain }, skinSize: { value: metres }, skinMix: { value: depth * strength } };
  mat.userData.skin = uniforms;
  mat.onBeforeCompile = (shader) => {
    Object.assign(shader.uniforms, uniforms);
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", "#include <common>\nvarying vec3 vSkinP;\nvarying vec3 vSkinN;")
      .replace("#include <begin_vertex>", `#include <begin_vertex>
vec4 skinP = vec4(position, 1.);
vec3 skinN = normal;
#ifdef USE_INSTANCING
skinP = instanceMatrix * skinP;
skinN = mat3(instanceMatrix) * skinN;
#endif
vSkinP = skinP.xyz;
vSkinN = normalize(skinN);`);
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", "#include <common>\nvarying vec3 vSkinP;\nvarying vec3 vSkinN;\nuniform sampler2D skinMap;\nuniform vec3 skinGain;\nuniform float skinSize;\nuniform float skinMix;")
      .replace("#include <map_fragment>", `#include <map_fragment>
vec3 skinA = abs(vSkinN);
vec2 skinUv = skinA.y > skinA.x && skinA.y > skinA.z ? vSkinP.xz : skinA.x > skinA.z ? vSkinP.zy : vSkinP.xy;
vec3 skinC = min(texture2D(skinMap, skinUv / skinSize).rgb * skinGain, vec3(3.));
diffuseColor.rgb *= mix(vec3(1.), skinC, skinMix);`);
  };
  mat.customProgramCacheKey = () => "skin";
  mat.needsUpdate = true;
  return mat;
}
