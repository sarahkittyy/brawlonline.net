import type { Kysely } from "kysely";

// The build of the game a replay was recorded on (replay_format.ts `gameBuild`, "<folder>:<hash>"): which game's
// stage names it shows and which game chip it is listed under (common/game_stages.ts).
export async function up(db: Kysely<any>): Promise<void> {
  await db.schema.alterTable("game").addColumn("game_build", "text").execute();
}

export async function down(db: Kysely<any>): Promise<void> {
  await db.schema.alterTable("game").dropColumn("game_build").execute();
}
