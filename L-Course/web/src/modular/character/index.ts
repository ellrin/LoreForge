export type {
  AgeGroup,
  Appearance,
  ArtStyle,
  BagStyle,
  CharacterAppearance,
  CharacterOutfit,
  ExpressionOption,
  FaceDetail,
  FaceShape,
  GenderOption,
  GlassesStyle,
  HairStyle,
  HandStyle,
  HatStyle,
  JacketStyle,
  RideStyle,
  TrousersStyle,
} from "./types";

export {
  APPEARANCE_FIELDS,
  APPEARANCE_KEYS,
  sameAppearance,
} from "./types";

export {
  APPEARANCE_STORAGE_KEY,
  CHARACTER_PRESETS,
  DEFAULT_APPEARANCE,
  bodyPresets as BODY_PRESETS,
  complexions as COMPLEXIONS,
  dyePalette as DYE_PALETTE,
  hairColourPalette as HAIR_COLOUR_PALETTE,
  loadSavedAppearance,
  proportions as STYLE_HEAD_PROPORTIONS,
  randomizeAppearance,
  rides as RIDES,
  sanitizeAppearance,
  saveAppearance,
  styles,
  traveller,
} from "./styles";

export {
  applyOutfitToAvatar,
  buildCitizenAvatar,
  buildLangGameAvatar,
  buildPedestrianNpc,
  disposeAvatar,
  isFaceLoaded,
  loadFace,
  poseAvatar,
  type CitizenAvatarHandle,
  type LangGameAvatarHandle,
} from "./model";

export {
  CharacterStudioPanel,
  type CharacterStudioPanelProps,
} from "./CharacterStudio";

export {
  TravellerPreview3D,
  type TravellerPreview3DProps,
} from "./TravellerPreview3D";
