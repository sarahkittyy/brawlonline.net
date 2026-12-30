import type { GameItem } from "./game_items";
import { MainPageDialog } from "./main_page_dialog";

export default {
  title: "pages/Home/MainPageDialog",
  component: MainPageDialog,
};

const pplus = { key: "game:pplus", name: "Project+", pplus: true } as GameItem;

export const ProjectPlus = () => (
  <MainPageDialog item={pplus} coversUrl={null} onAnswer={() => undefined} onClose={() => undefined} />
);
