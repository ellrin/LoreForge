import type { Group } from "three";
import type { ArtBuildingHooks } from "../../../../contracts/types";
import { CAMPUS_BUILDINGS } from "../roadGraph";
import { futuristExterior as exterior } from "./exteriors/futurist";
import { buildComputeLabInterior } from "./interiors/computeLab";
import { commons } from "./interiors/commons";
import { studio } from "./interiors/studios";

export const artBuildingHooks: ArtBuildingHooks<Group> = {
  version: "campus-art/1",
  supportedBuildings: CAMPUS_BUILDINGS.map((b) => b.id),
  supportedTemplates: [
    "compute-lab",
    "lecture-hall",
    "engineering-lab",
    "observation-lab",
    "seminar-salon",
    "immersion-street",
    "generic-seminar",
    "home-base",
  ],
  buildBuildingExterior: exterior,
  buildClassroomInterior(spec, room, ctx) {
    switch (spec.templateId) {
      case "compute-lab":
        return buildComputeLabInterior(spec, room, ctx);
      case "lecture-hall":
      case "engineering-lab":
      case "observation-lab":
        return studio(spec.templateId, spec, room, ctx);
      default:
        return commons(spec.templateId, spec, room, ctx);
    }
  },
};

export default artBuildingHooks;
