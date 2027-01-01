import { useEffect, useRef, useState } from "react";
import * as T from "three";
import {
  APPEARANCE_FIELDS,
  sameAppearance,
  type CharacterAppearance,
} from "./types";
import {
  applyOutfitToAvatar,
  buildCitizenAvatar,
  disposeAvatar,
  loadFace,
  poseAvatar,
} from "./model";
import {
  DEFAULT_APPEARANCE,
  bodyPresets,
  complexions,
  dyePalette,
  hairColourPalette,
  proportions,
  randomizeAppearance,
  sanitizeAppearance,
  saveAppearance,
  styles,
  traveller,
} from "./styles";
import "./studio.css";

const TABS = ["Looks", "Face", "Hair", "Body", "Clothes", "Gear"] as const;
type StudioTab = (typeof TABS)[number];

const LABELS: Record<string, string> = {
  // Tabs
  Looks: "精選造型",
  Face: "捏臉雕塑",
  Hair: "髮型髮色",
  Body: "身材體型",
  Clothes: "服裝搭配",
  Gear: "配件載具",
  // Art style
  Cyberpunk: "寫實比例",
  "Neon Chibi": "霓虹Ｑ版",
  // Age
  "Young adult": "青年",
  Adult: "壯年",
  "Middle-aged": "中年",
  Senior: "熟齡",
  // Gender
  Woman: "女性",
  Man: "男性",
  Nonbinary: "中性",
  // Face shape
  Oval: "鵝蛋臉",
  Heart: "心形臉",
  Angular: "稜角臉",
  Round: "圓潤臉",
  // Expression
  Smile: "微笑",
  Joy: "開懷",
  Wonder: "驚喜",
  Wink: "眨眼",
  // 20 Hairstyles
  Crop: "俐落短髮",
  Sweep: "側分梳",
  Undercut: "側剃頭",
  Shaved: "極短平頭",
  Quiff: "飛機頭",
  SlickBack: "油頭後梳",
  MessyFringe: "層次瀏海",
  Curtains: "中分瀏海",
  Pompadour: "龐畢度",
  ManBun: "後紮髮髻",
  Bob: "鮑伯頭",
  Pixie: "精靈短髮",
  Ponytail: "高馬尾",
  Twintails: "雙馬尾",
  Waves: "波浪長捲",
  LongStraight: "柔順長直",
  HalfUp: "半丸子頭",
  LowBun: "低盤包頭",
  TwinBuns: "雙丸子頭",
  SideBraid: "側編麻花辮",
  // Face details
  Natural: "自然",
  Freckles: "雀斑",
  Circuit: "賽博紋",
  Beard: "鬍鬚",
  // 8 Jackets / Tops
  Wardrobe: "針織毛衣",
  TShirt: "休閒Ｔ恤",
  Hoodie: "連帽衛衣",
  Overcoat: "長版大衣",
  Bomber: "飛行夾克",
  Trench: "經典風衣",
  Cyber: "科技夾克",
  Magic: "魔法學院服",
  // 6 Bottoms
  Tapered: "錐形長褲",
  Cargo: "機能工裝褲",
  Wide: "垂墜寬褲",
  Shorts: "及膝短褲",
  Pleated: "百褶短裙",
  LongSkirt: "垂墜長裙",
  // Hats
  None: "無",
  Beret: "貝雷帽",
  Beanie: "針織毛帽",
  Witch: "巫師帽",
  FlatCap: "報童帽",
  // Eyewear
  Square: "方框",
  "Cat-eye": "貓眼框",
  Tinted: "墨鏡",
  Visor: "科技護目鏡",
  // Bags
  Satchel: "學院斜背包",
  Rucksack: "機能後背包",
  // Handhelds
  Free: "空手",
  Umbrella: "雨傘",
  Suitcase: "登機箱",
  Coffee: "外帶咖啡",
  // Rides
  Broom: "飛天掃帚",
  Jetpack: "噴射滑板",
  // Curated looks
  "Chrome drifter": "鉻光浪客",
  "Night courier": "夜行信使",
  "Neon runner": "霓虹跑者",
  "Magical girl": "魔法少女",
  Traveller: "校園旅人",
  "Rainy day": "雨日散步",
  // Body presets
  Petite: "嬌小",
  Slim: "纖細",
  Regular: "標準",
  Athletic: "健壯",
  Broad: "寬厚",
  // Hair colour names
  "Soft black": "柔黑",
  Espresso: "深咖啡",
  Chestnut: "栗棕",
  Auburn: "紅棕",
  Copper: "銅橘",
  Honey: "蜂蜜金",
  Blonde: "金黃",
  Silver: "銀灰",
  Platinum: "白金",
  "Ice blue": "冰藍",
  Indigo: "靛藍",
  Violet: "紫羅蘭",
  Rose: "玫瑰紅",
  "Neon pink": "霓虹粉",
  Cyan: "青色",
  Mint: "薄荷綠",
};

const PRESET_NOTES = [
  "高領長大衣・墨鏡・工裝褲",
  "脈衝耳機・科技夾克・高馬尾",
  "冰藍側剃・機能裝・噴射滑板",
  "雙馬尾・百褶裙・飛天掃帚",
  "針織疊穿・斜背包・日常風格",
  "貝雷帽・經典風衣・雨傘",
];

const SPEED_CHIPS = [
  { mult: 1.0, label: "1.0x 散步" },
  { mult: 2.0, label: "2.0x 快走" },
  { mult: 2.8, label: "2.8x 推薦" },
  { mult: 3.6, label: "3.6x 疾行" },
] as const;

function StagePreview({
  look,
  close,
  editingFace,
  mounted,
}: {
  look: CharacterAppearance;
  close: boolean;
  editingFace: boolean;
  mounted: boolean;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const view = useRef<{
    draw: (next: CharacterAppearance, close: boolean, mounted: boolean, turn?: number) => void;
  } | null>(null);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    let active = true;
    void loadFace().finally(() => {
      if (active) setReady(true);
    });
    return () => {
      active = false;
    };
  }, []);

  const dragStartX = useRef(0);
  const yaw = useRef(-0.24);
  const initialLookRef = useRef(look);
  initialLookRef.current = look;

  useEffect(() => {
    if (!ready) return;
    const el = canvas.current;
    if (!el) return;

    let renderer: T.WebGLRenderer;
    try {
      renderer = new T.WebGLRenderer({ canvas: el, antialias: true, alpha: true });
    } catch {
      return;
    }
    renderer.setPixelRatio(Math.min(Math.max(1.5, window.devicePixelRatio || 1), 2));
    renderer.shadowMap.enabled = true;
    renderer.shadowMap.type = T.PCFShadowMap;

    const scene = new T.Scene();
    const camera = new T.OrthographicCamera(-1, 1, 1, -1, 0.1, 12);
    const avatar = buildCitizenAvatar({ appearance: initialLookRef.current });

    scene.add(avatar.root, new T.HemisphereLight(0xfff7ff, 0xd8c8d4, 1.72));
    const key = new T.DirectionalLight(0xfff0fa, 2.45);
    key.position.set(-3.2, 3.6, 4);
    key.target.position.set(0, 1.32, 0);
    key.castShadow = true;
    Object.assign(key.shadow.camera, {
      near: 1,
      far: 9,
      left: -1.3,
      right: 1.3,
      bottom: -1.3,
      top: 1.3,
    });
    key.shadow.camera.updateProjectionMatrix();
    key.shadow.mapSize.set(1024, 1024);
    key.shadow.normalBias = 0.003;
    key.shadow.bias = -0.0001;
    key.shadow.radius = 3;
    scene.add(key, key.target);

    const rim = new T.DirectionalLight(0x34eaff, 4.4);
    rim.position.set(2, 2, -3);
    scene.add(rim);

    let zoom = false;
    let riding = false;
    let sizedW = 0;
    let sizedH = 0;

    function render() {
      const w = el!.clientWidth;
      const h = el!.clientHeight;
      if (!w || !h) return;
      if (w !== sizedW || h !== sizedH) {
        renderer.setSize(w, h, false);
        sizedW = w;
        sizedH = h;
      }
      const a = avatar.look;
      const size = a.headSize / 100;
      const scale = a.height / (143 + 42 * size);
      const ratio = w / h;
      const hat = a.hat === "Witch";
      const tall = hat || (!riding && a.hand === "Umbrella");
      const span = zoom
        ? Math.max(hat ? 0.98 : 0.78, 0.82 / ratio) * Math.max(0.86, size) * scale
        : riding
          ? scale *
            Math.max(
              2.28 + size * 0.45 + (hat ? 0.4 : 0),
              (a.ride === "Broom" ? 3.48 : 1.42) / ratio,
            )
          : Math.max(((tall ? 2.68 : 2.38) * a.height) / 185, 1.38 / ratio);
      const y = zoom
        ? scale * (avatar.head.position.y + (hat ? 0.24 : 0.145) * size)
        : (a.height / 200) * (tall ? 1.08 : 0.96) + (riding ? 0.19 * scale : 0);

      camera.left = (-span * ratio) / 2;
      camera.right = -camera.left;
      camera.top = span / 2;
      camera.bottom = -camera.top;
      camera.position.set(0, y + (zoom ? 0.08 : 0.45), 4);
      camera.lookAt(0, y, 0);
      camera.updateProjectionMatrix();

      avatar.root.rotation.y = yaw.current;
      avatar.root.traverse((part) => {
        if (part instanceof T.Mesh) part.castShadow = part.receiveShadow = true;
      });
      poseAvatar(avatar, 0, riding);
      if (!riding && a.style === "Cyberpunk" && !zoom && a.hand === "Free") {
        avatar.leftArm.rotation.x = -0.13;
        avatar.rightArm.rotation.x = 0.11;
        avatar.head.rotation.y = 0.12;
        avatar.head.rotation.z = 0.032;
        avatar.rightLeg.rotation.z = 0.047;
      } else {
        avatar.head.rotation.y = 0;
      }
      renderer.render(scene, camera);
    }

    view.current = {
      draw(next, isClose, isMounted, turn = 0) {
        applyOutfitToAvatar(avatar, { appearance: next });
        yaw.current += turn;
        zoom = isClose;
        riding = isMounted && !zoom && avatar.look.ride !== "None";
        render();
      },
    };

    const observer = new ResizeObserver(() => {
      renderer.setSize(el.clientWidth, el.clientHeight, false);
      render();
    });
    observer.observe(el);

    return () => {
      observer.disconnect();
      view.current = null;
      disposeAvatar(avatar.root);
      key.shadow.dispose();
      renderer.dispose();
    };
  }, [ready]);

  function rotate(turn: number) {
    view.current?.draw(look, close, mounted, turn);
  }

  useEffect(() => {
    view.current?.draw(look, close, mounted);
  }, [look, close, mounted, ready]);

  return (
    <div className="lc-studio-stage" data-style={look.style ?? traveller.style}>
      <div className="lc-studio-stage-top">
        {editingFace ? (
          <div className="lc-studio-turn lc-studio-views">
            <button type="button" onClick={() => rotate(-yaw.current)}>
              正面
            </button>
            <button type="button" onClick={() => rotate(Math.PI / 4 - yaw.current)}>
              斜側面
            </button>
            <button type="button" onClick={() => rotate(Math.PI / 2 - yaw.current)}>
              側面
            </button>
          </div>
        ) : (
          <span className="lc-studio-hint">拖曳人物可旋轉檢視</span>
        )}
      </div>
      <div className="lc-studio-viewport">
        {!close && <div className="lc-studio-shadow" />}
        <canvas
          ref={canvas}
          aria-label="3D 角色即時預覽，可左右拖曳旋轉"
          onPointerDown={(e) => {
            dragStartX.current = e.clientX;
            e.currentTarget.setPointerCapture(e.pointerId);
          }}
          onPointerMove={(e) => {
            if (e.currentTarget.hasPointerCapture(e.pointerId)) {
              rotate((e.clientX - dragStartX.current) * 0.016);
              dragStartX.current = e.clientX;
            }
          }}
        />
      </div>
      <div className="lc-studio-stage-bottom">
        <div className="lc-studio-turn">
          <button type="button" aria-label="向左旋轉" onClick={() => rotate(-Math.PI / 4)}>
            ↶
          </button>
          <button type="button" onClick={() => rotate(Math.PI)}>
            轉身
          </button>
          <button type="button" aria-label="向右旋轉" onClick={() => rotate(Math.PI / 4)}>
            ↷
          </button>
        </div>
      </div>
    </div>
  );
}

export interface CharacterStudioPanelProps {
  appearance: CharacterAppearance;
  onChange: (appearance: CharacterAppearance) => void;
  onClose?: () => void;
  walkSpeed?: number;
  onWalkSpeedChange?: (mult: number) => void;
  /** Set true only when mounted standalone without an outer Settings speed tab. */
  showWalkSpeed?: boolean;
  /** Hide duplicate heading when already embedded inside an outer Settings modal. */
  embedded?: boolean;
}

export function CharacterStudioPanel({
  appearance,
  onChange,
  onClose,
  walkSpeed,
  onWalkSpeedChange,
  showWalkSpeed = false,
  embedded = false,
}: CharacterStudioPanelProps) {
  const initialRef = useRef<CharacterAppearance>(sanitizeAppearance(appearance));
  const [look, setLocalLook] = useState<CharacterAppearance>(() => sanitizeAppearance(appearance));
  const [tab, setTab] = useState<StudioTab>("Looks");
  const [close, setClose] = useState(false);
  const [tryRide, setTryRide] = useState(false);

  // Sync if parent externally changes appearance
  useEffect(() => {
    const clean = sanitizeAppearance(appearance);
    setLocalLook((prev) => (sameAppearance(prev, clean) ? prev : clean));
  }, [appearance]);

  const commit = (next: CharacterAppearance) => {
    const clean = sanitizeAppearance(next);
    setLocalLook(clean);
    saveAppearance(clean);
    onChange(clean);
  };

  function update<K extends keyof CharacterAppearance>(key: K, value: CharacterAppearance[K]) {
    if (key === "ride") {
      setTryRide(value !== "None");
      setClose(false);
    }
    commit({ ...look, [key]: value });
  }

  const presetName = Object.keys(styles).find((name) => sameAppearance(styles[name], look));
  const baseUrl = import.meta.env.BASE_URL ?? "./";

  function choose(key: keyof CharacterAppearance, label: string) {
    const field = APPEARANCE_FIELDS[key];
    if (!("options" in field)) return null;
    return (
      <fieldset className="lc-studio-group">
        <legend>{label}</legend>
        <div className="lc-studio-chips">
          {field.options.map((option) => (
            <button
              type="button"
              key={option}
              aria-pressed={(key === "style" ? (look.style ?? traveller.style) : look[key]) === option}
              onClick={() => {
                if (key === "style" && (option === "Cyberpunk" || option === "Neon Chibi")) {
                  commit({ ...look, style: option, headSize: proportions[option] });
                } else {
                  update(key, option as CharacterAppearance[typeof key]);
                }
              }}
            >
              {key === "glasses" && option === "Round" ? "圓框" : (LABELS[option] ?? option)}
            </button>
          ))}
        </div>
      </fieldset>
    );
  }

  function dye(
    key: "eyes" | "skin" | "accent" | "fabric" | "bottom" | "glove" | "lens",
    label: string,
  ) {
    const list = key === "skin" ? complexions : dyePalette;
    return (
      <fieldset className="lc-studio-group lc-studio-dyes">
        <legend>{label}</legend>
        <div className="lc-studio-swatch-row">
          {list.map((value) => (
            <button
              type="button"
              aria-pressed={look[key] === value}
              key={value}
              style={{ backgroundColor: value }}
              aria-label={`${label} ${value}`}
              onClick={() => update(key, value)}
            />
          ))}
          <input
            type="color"
            value={look[key] ?? "#302039"}
            aria-label={`自訂${label}`}
            onChange={(e) => update(key, e.target.value)}
          />
        </div>
      </fieldset>
    );
  }

  function slider(
    key:
      | "height"
      | "build"
      | "shoulders"
      | "headSize"
      | "jawWidth"
      | "noseBridge"
      | "faceLength"
      | "eyeSize",
    label: string,
  ) {
    const spec = APPEARANCE_FIELDS[key];
    const current = look[key] ?? 100;
    return (
      <label className="lc-studio-slider">
        <span className="lc-studio-slider-head">
          <span>{label}</span>
          <output>
            {current} {key === "height" ? "cm" : "%"}
          </output>
        </span>
        <input
          aria-label={label}
          type="range"
          min={spec.minValue}
          max={spec.maxValue}
          value={current}
          onChange={(e) => update(key, Number(e.target.value))}
        />
      </label>
    );
  }

  const speedVal = walkSpeed ?? 2.8;

  return (
    <div className="lc-studio" data-testid="character-studio-panel">
      <StagePreview
        mounted={tab === "Gear" && tryRide}
        look={look}
        close={close}
        editingFace={(tab === "Face" || tab === "Hair") && close}
      />
      <div className="lc-studio-tools">
        <header className={`lc-studio-header${embedded ? " is-embedded" : ""}`}>
          <div className="lc-studio-title">
            {!embedded && <h2>角色造型與設定</h2>}
            <p className="lc-studio-meta">
              {presetName ? LABELS[presetName] : "自訂造型"} · {look.height} cm
            </p>
          </div>
          <div className="lc-studio-head-actions">
            <button type="button" onClick={() => setClose((c) => !c)}>
              {close ? "全身檢視" : "臉部特寫"}
            </button>
            <button type="button" onClick={() => commit(randomizeAppearance(look))}>
              隨機造型
            </button>
          </div>
        </header>

        {showWalkSpeed && onWalkSpeedChange && (
          <div className="lc-studio-speed" role="group" aria-label="校園移動速度設定">
            <div className="lc-studio-speed-row">
              <span className="lc-studio-speed-label">校園移動速度</span>
              <output className="lc-studio-speed-val">{speedVal.toFixed(1)}x</output>
            </div>
            <input
              type="range"
              aria-label="校園移動速度倍率"
              min={1.0}
              max={4.0}
              step={0.1}
              value={speedVal}
              onChange={(e) => onWalkSpeedChange(Number(e.target.value))}
            />
            <div className="lc-studio-speed-chips">
              {SPEED_CHIPS.map((c) => (
                <button
                  type="button"
                  key={c.mult}
                  aria-pressed={Math.abs(speedVal - c.mult) < 0.06}
                  onClick={() => onWalkSpeedChange(c.mult)}
                >
                  {c.label}
                </button>
              ))}
            </div>
          </div>
        )}

        <nav className="lc-studio-tabs" aria-label="角色自訂分類">
          {TABS.map((t) => (
            <button
              type="button"
              key={t}
              aria-pressed={tab === t}
              onClick={() => {
                setTab(t);
                setTryRide(false);
                setClose(t === "Face" || t === "Hair");
              }}
            >
              {LABELS[t]}
            </button>
          ))}
        </nav>

        <div className="lc-studio-options" key={tab}>
          {tab === "Looks" && (
            <>
              {choose("style", "角色比例風格")}
              <div className="lc-studio-presets">
                {Object.entries(styles).map(([name, preset], i) => (
                  <button
                    type="button"
                    key={name}
                    className="lc-studio-preset"
                    onClick={() => commit(preset)}
                    aria-pressed={presetName === name}
                  >
                    <img
                      alt=""
                      width={44}
                      height={44}
                      src={`${baseUrl}characters/${name.toLowerCase().replaceAll(" ", "-")}.webp`}
                    />
                    <span className="lc-studio-preset-text">
                      <strong>{LABELS[name] ?? name}</strong>
                      <small>{PRESET_NOTES[i]}</small>
                    </span>
                    <span
                      className="lc-studio-preset-dots"
                      style={{
                        background: preset.accent,
                        boxShadow: `-14px 0 ${preset.fabric}, -28px 0 ${preset.hairColour}`,
                      }}
                    />
                  </button>
                ))}
              </div>
            </>
          )}

          {tab === "Face" && (
            <>
              {choose("style", "角色比例風格")}
              {choose("face", "臉形輪廓")}
              <div className="lc-studio-proportions">
                {slider("jawWidth", "下顎寬度")}
                {slider("faceLength", "下半臉長度")}
                {slider("noseBridge", "鼻樑高度")}
                {slider("eyeSize", "眼睛大小")}
              </div>
              {choose("expression", "表情神態")}
              {choose("detail", "臉部特徵")}
              {dye("eyes", "瞳孔顏色")}
            </>
          )}

          {tab === "Hair" && (
            <>
              {choose("hair", "髮型款式")}
              <fieldset className="lc-studio-group">
                <legend>髮色選擇</legend>
                <div className="lc-studio-hair-colours">
                  {Object.entries(hairColourPalette).map(([name, colour]) => (
                    <button
                      type="button"
                      key={colour}
                      aria-label={`髮色：${LABELS[name] ?? name}`}
                      aria-pressed={look.hairColour.toLowerCase() === colour}
                      onClick={() => update("hairColour", colour)}
                    >
                      <span className="lc-studio-hair-dot" style={{ backgroundColor: colour }} />
                      <span>{LABELS[name] ?? name}</span>
                    </button>
                  ))}
                  <label className="lc-studio-custom-hair">
                    <input
                      type="color"
                      value={look.hairColour}
                      aria-label="自訂髮色"
                      onChange={(e) => update("hairColour", e.target.value)}
                    />
                    <span>自訂色</span>
                  </label>
                </div>
              </fieldset>
            </>
          )}

          {tab === "Body" && (
            <>
              {choose("gender", "性別體態")}
              {choose("age", "年齡層")}
              {dye("skin", "膚色")}
              <fieldset className="lc-studio-group">
                <legend>快速體型預設</legend>
                <div className="lc-studio-chips">
                  {Object.entries(bodyPresets).map(([name, preset]) => (
                    <button
                      type="button"
                      key={name}
                      aria-pressed={
                        look.height === preset.height &&
                        look.build === preset.build &&
                        look.shoulders === preset.shoulders
                      }
                      onClick={() => commit({ ...look, ...preset })}
                    >
                      {LABELS[name] ?? name}
                    </button>
                  ))}
                </div>
              </fieldset>
              <div className="lc-studio-proportions">
                {slider("height", "身高")}
                {slider("headSize", "頭身比例")}
                {slider("build", "體格寬度")}
                {slider("shoulders", "肩寬")}
              </div>
            </>
          )}

          {tab === "Clothes" && (
            <>
              {choose("jacket", "上衣外套")}
              {dye("fabric", "布料主色")}
              {dye("accent", "滾邊與點綴色")}
              {choose("trousers", "下身款式")}
              {dye("bottom", "下身顏色")}
              <fieldset className="lc-studio-group">
                <legend>手套與圍巾</legend>
                <div className="lc-studio-chips">
                  <button
                    type="button"
                    aria-pressed={!!look.glove}
                    onClick={() => update("glove", look.glove ? undefined : "#251e32")}
                  >
                    {look.glove ? "已戴手套" : "戴上手套"}
                  </button>
                  <button
                    type="button"
                    aria-pressed={!!look.scarf}
                    onClick={() => update("scarf", !look.scarf)}
                  >
                    學院圍巾
                  </button>
                </div>
              </fieldset>
              {look.glove && dye("glove", "手套顏色")}
            </>
          )}

          {tab === "Gear" && (
            <>
              {choose("hat", "帽子")}
              {choose("glasses", "眼鏡")}
              {look.glasses === "Tinted" && dye("lens", "鏡片顏色")}
              <fieldset className="lc-studio-group">
                <legend>頭戴裝置</legend>
                <div className="lc-studio-chips">
                  <button
                    type="button"
                    aria-pressed={!!look.headset}
                    onClick={() => update("headset", !look.headset)}
                  >
                    脈衝耳機
                  </button>
                </div>
              </fieldset>
              {choose("bag", "背包款式")}
              {choose("hand", "手持配件")}
              {choose("ride", "代步載具")}
              {look.ride !== "None" && (
                <div className="lc-studio-chips">
                  <button
                    type="button"
                    aria-pressed={tryRide && !close}
                    onClick={() => {
                      setTryRide(close || !tryRide);
                      setClose(false);
                    }}
                  >
                    {tryRide && !close ? "結束試乘預覽" : "開啟試乘預覽"}
                  </button>
                </div>
              )}
            </>
          )}
        </div>

        <footer className="lc-studio-footer">
          <div className="lc-studio-footer-left">
            <button
              type="button"
              onClick={() => commit(DEFAULT_APPEARANCE)}
              disabled={sameAppearance(look, DEFAULT_APPEARANCE)}
            >
              恢復預設
            </button>
            <button
              type="button"
              onClick={() => commit(initialRef.current)}
              disabled={sameAppearance(look, initialRef.current)}
            >
              還原變更
            </button>
          </div>
          {onClose && (
            <button type="button" className="lc-studio-save" onClick={onClose}>
              套用並關閉
            </button>
          )}
        </footer>
      </div>
    </div>
  );
}

export default CharacterStudioPanel;
