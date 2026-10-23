//! The local SQLite database in `~/.local/share/oche/oche.db`.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, SubsecRound, Utc};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Row, Sqlite, SqlitePool, Transaction};

use super::{
    new_id, AtcTotals, CricketTotals, GamePoint, GameRecord, GameSummary, GameValue, HeatCell, LegRecord, Player, PlayerResult, PlayerStats,
    SegmentCount, TurnRecord, Variant,
};

pub struct Local {
    pub pool: SqlitePool,
    /// Whether changes are queued for the remote database.
    tracking: AtomicBool,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Imported {
    pub players: usize,
    pub games: usize,
}

/// A queued change; `id` is the newest outbox row for the entity.
#[derive(Debug, Clone, PartialEq)]
pub struct OutboxItem {
    pub id: i64,
    pub entity: String,
    pub entity_id: String,
    pub op: String,
}

impl Local {
    pub async fn open(path: &Path) -> Result<Self, sqlx::Error> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal);
        Self::with(SqlitePoolOptions::new().max_connections(4).connect_with(options).await?).await
    }

    #[cfg(test)]
    pub async fn memory() -> Result<Self, sqlx::Error> {
        let options = SqliteConnectOptions::new().in_memory(true).foreign_keys(true);
        Self::with(SqlitePoolOptions::new().max_connections(1).connect_with(options).await?).await
    }

    async fn with(pool: SqlitePool) -> Result<Self, sqlx::Error> {
        sqlx::migrate!("./migrations/sqlite").run(&pool).await?;
        Ok(Self { pool, tracking: AtomicBool::new(false) })
    }

    pub fn set_tracking(&self, on: bool) {
        self.tracking.store(on, Ordering::Relaxed);
    }

    async fn enqueue(&self, tx: &mut Transaction<'_, Sqlite>, entity: &str, id: &str, op: &str) -> Result<(), sqlx::Error> {
        if !self.tracking.load(Ordering::Relaxed) {
            return Ok(());
        }
        sqlx::query("INSERT INTO sync_outbox (entity, entity_id, op, created_at) VALUES (?, ?, ?, ?)")
            .bind(entity)
            .bind(id)
            .bind(op)
            .bind(Utc::now())
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    pub async fn players(&self) -> Result<Vec<Player>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, name, created_at, archived_at FROM players WHERE archived_at IS NULL ORDER BY name COLLATE NOCASE",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(player_row).collect()
    }

    pub async fn player(&self, id: &str) -> Result<Option<Player>, sqlx::Error> {
        sqlx::query("SELECT id, name, created_at, archived_at FROM players WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .as_ref()
            .map(player_row)
            .transpose()
    }

    /// The active player with this name (ignoring case), created if there is none.
    pub async fn player_named(&self, name: &str) -> Result<Player, sqlx::Error> {
        let name = name.trim();
        let found = sqlx::query(
            "SELECT id, name, created_at, archived_at FROM players
             WHERE archived_at IS NULL AND name = ? COLLATE NOCASE ORDER BY created_at LIMIT 1",
        )
        .bind(name)
        .fetch_optional(&self.pool)
        .await?;
        if let Some(row) = found {
            return player_row(&row);
        }
        let player = Player { id: new_id(), name: name.to_owned(), created_at: Utc::now().trunc_subsecs(6), archived_at: None };
        let mut tx = self.pool.begin().await?;
        sqlx::query("INSERT INTO players (id, name, created_at) VALUES (?, ?, ?)")
            .bind(&player.id)
            .bind(&player.name)
            .bind(player.created_at)
            .execute(&mut *tx)
            .await?;
        self.enqueue(&mut tx, "player", &player.id, "upsert").await?;
        tx.commit().await?;
        Ok(player)
    }

    /// Stores the game, replacing whatever was stored under its id.
    pub async fn save_game(&self, g: &GameRecord) -> Result<(), sqlx::Error> {
        self.write_game(g, true).await
    }

    async fn write_game(&self, g: &GameRecord, track: bool) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO games (id, mode, settings_json, started_at, finished_at, winner_id) VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET mode = excluded.mode, settings_json = excluded.settings_json,
               started_at = excluded.started_at, finished_at = excluded.finished_at, winner_id = excluded.winner_id",
        )
        .bind(&g.id)
        .bind(&g.mode)
        .bind(g.settings.to_string())
        .bind(g.started_at)
        .bind(g.finished_at)
        .bind(&g.winner_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM game_players WHERE game_id = ?").bind(&g.id).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM legs WHERE game_id = ?").bind(&g.id).execute(&mut *tx).await?;

        for (seat, player) in g.players.iter().enumerate() {
            sqlx::query("INSERT INTO game_players (game_id, player_id, seat) VALUES (?, ?, ?)")
                .bind(&g.id)
                .bind(player)
                .bind(seat as i32)
                .execute(&mut *tx)
                .await?;
        }
        for leg in &g.legs {
            let leg_id = new_id();
            sqlx::query(
                "INSERT INTO legs (id, game_id, set_no, leg_no, starter_id, winner_id) VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(&leg_id)
            .bind(&g.id)
            .bind(leg.set_no)
            .bind(leg.leg_no)
            .bind(&leg.starter_id)
            .bind(&leg.winner_id)
            .execute(&mut *tx)
            .await?;
            for turn in &leg.turns {
                let turn_id = new_id();
                sqlx::query(
                    "INSERT INTO turns (id, leg_id, player_id, turn_no, target, score_before, scored, bust, checkout)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(&turn_id)
                .bind(&leg_id)
                .bind(&turn.player_id)
                .bind(turn.turn_no)
                .bind(&turn.target)
                .bind(turn.score_before)
                .bind(turn.scored)
                .bind(turn.bust)
                .bind(turn.checkout)
                .execute(&mut *tx)
                .await?;
                for (n, d) in turn.darts.iter().enumerate() {
                    sqlx::query(
                        "INSERT INTO darts (id, turn_id, dart_no, segment, ring, multiplier, points) VALUES (?, ?, ?, ?, ?, ?, ?)",
                    )
                    .bind(new_id())
                    .bind(&turn_id)
                    .bind(n as i32 + 1)
                    .bind(d.segment)
                    .bind(&d.ring)
                    .bind(d.multiplier())
                    .bind(d.points)
                    .execute(&mut *tx)
                    .await?;
                }
            }
        }
        if track {
            self.enqueue(&mut tx, "game", &g.id, "upsert").await?;
        }
        tx.commit().await
    }

    /// Adds players and games from the remote database that are not here yet.
    /// Local data wins: games already stored locally are left alone. Nothing is queued for pushing.
    pub async fn import(&self, players: &[Player], games: &[GameRecord]) -> Result<Imported, sqlx::Error> {
        let mut done = Imported::default();
        for p in players {
            let added = sqlx::query(
                "INSERT INTO players (id, name, created_at, archived_at) VALUES (?, ?, ?, ?) ON CONFLICT (id) DO NOTHING",
            )
            .bind(&p.id)
            .bind(&p.name)
            .bind(p.created_at)
            .bind(p.archived_at)
            .execute(&self.pool)
            .await?;
            done.players += added.rows_affected() as usize;
        }
        for g in games {
            let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM games WHERE id = ?)")
                .bind(&g.id)
                .fetch_one(&self.pool)
                .await?;
            if !exists {
                self.write_game(g, false).await?;
                done.games += 1;
            }
        }
        Ok(done)
    }

    pub async fn delete_game(&self, id: &str) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM games WHERE id = ?").bind(id).execute(&mut *tx).await?;
        self.enqueue(&mut tx, "game", id, "delete").await?;
        tx.commit().await
    }

    pub async fn load_game(&self, id: &str) -> Result<Option<GameRecord>, sqlx::Error> {
        let Some(g) = sqlx::query("SELECT * FROM games WHERE id = ?").bind(id).fetch_optional(&self.pool).await?
        else {
            return Ok(None);
        };
        let players = sqlx::query_scalar("SELECT player_id FROM game_players WHERE game_id = ? ORDER BY seat")
            .bind(id)
            .fetch_all(&self.pool)
            .await?;
        let leg_rows = sqlx::query("SELECT * FROM legs WHERE game_id = ? ORDER BY set_no, leg_no")
            .bind(id)
            .fetch_all(&self.pool)
            .await?;
        let mut legs = Vec::with_capacity(leg_rows.len());
        for l in leg_rows {
            let leg_id: String = l.try_get("id")?;
            let turn_rows = sqlx::query("SELECT * FROM turns WHERE leg_id = ? ORDER BY turn_no")
                .bind(&leg_id)
                .fetch_all(&self.pool)
                .await?;
            let mut turns = Vec::with_capacity(turn_rows.len());
            for t in turn_rows {
                let turn_id: String = t.try_get("id")?;
                let darts = sqlx::query("SELECT segment, ring, points FROM darts WHERE turn_id = ? ORDER BY dart_no")
                    .bind(&turn_id)
                    .fetch_all(&self.pool)
                    .await?
                    .iter()
                    .map(|d| {
                        Ok(super::DartRecord {
                            segment: d.try_get("segment")?,
                            ring: d.try_get("ring")?,
                            points: d.try_get("points")?,
                        })
                    })
                    .collect::<Result<_, sqlx::Error>>()?;
                turns.push(TurnRecord {
                    player_id: t.try_get("player_id")?,
                    turn_no: t.try_get("turn_no")?,
                    target: t.try_get("target")?,
                    score_before: t.try_get("score_before")?,
                    scored: t.try_get("scored")?,
                    bust: t.try_get("bust")?,
                    checkout: t.try_get("checkout")?,
                    darts,
                });
            }
            legs.push(LegRecord {
                set_no: l.try_get("set_no")?,
                leg_no: l.try_get("leg_no")?,
                starter_id: l.try_get("starter_id")?,
                winner_id: l.try_get("winner_id")?,
                turns,
            });
        }
        let settings: String = g.try_get("settings_json")?;
        Ok(Some(GameRecord {
            id: g.try_get("id")?,
            mode: g.try_get("mode")?,
            settings: serde_json::from_str(&settings).unwrap_or_default(),
            started_at: g.try_get("started_at")?,
            finished_at: g.try_get("finished_at")?,
            winner_id: g.try_get("winner_id")?,
            players,
            legs,
        }))
    }

    /// The most recent games, newest first, with per-player totals.
    pub async fn games(&self, limit: i64) -> Result<Vec<GameSummary>, sqlx::Error> {
        self.summaries("SELECT * FROM games ORDER BY started_at DESC LIMIT ?2", None, None, limit).await
    }

    /// The most recent games of one player, newest first.
    pub async fn games_of(&self, player: &str, since: Option<DateTime<Utc>>, limit: i64) -> Result<Vec<GameSummary>, sqlx::Error> {
        self.summaries(
            "SELECT * FROM games WHERE id IN (SELECT game_id FROM game_players WHERE player_id = ?1)
               AND (?3 IS NULL OR started_at >= ?3)
             ORDER BY started_at DESC LIMIT ?2",
            Some(player),
            since,
            limit,
        )
        .await
    }

    async fn summaries(
        &self,
        games: &'static str,
        player: Option<&str>,
        since: Option<DateTime<Utc>>,
        limit: i64,
    ) -> Result<Vec<GameSummary>, sqlx::Error> {
        let sql = SUMMARIES.replace("{games}", games);
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(player)
            .bind(limit)
            .bind(since)
            .fetch_all(&self.pool)
            .await?;
        let mut games: Vec<GameSummary> = Vec::new();
        for r in rows {
            let id: String = r.try_get("id")?;
            if games.last().is_none_or(|g| g.id != id) {
                let settings: String = r.try_get("settings_json")?;
                games.push(GameSummary {
                    id,
                    mode: r.try_get("mode")?,
                    settings: serde_json::from_str(&settings).unwrap_or_default(),
                    started_at: r.try_get("started_at")?,
                    finished_at: r.try_get("finished_at")?,
                    winner_id: r.try_get("winner_id")?,
                    legs: r.try_get("legs")?,
                    players: Vec::new(),
                });
            }
            games.last_mut().unwrap().players.push(PlayerResult {
                id: r.try_get("player_id")?,
                name: r.try_get("name")?,
                legs_won: r.try_get("legs_won")?,
                scored: r.try_get("scored")?,
                darts: r.try_get("darts")?,
                turns: r.try_get("turns")?,
            });
        }
        Ok(games)
    }

    /// Everything the statistics view shows for one player.
    /// Game variants the player has played since `since`, most played first.
    pub async fn variants(&self, player: &str, since: Option<DateTime<Utc>>) -> Result<Vec<Variant>, sqlx::Error> {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {VARIANT} AS key, g.mode, COUNT(*) AS games, MAX(g.started_at) AS last_played
             FROM games g
             WHERE g.id IN (SELECT game_id FROM game_players WHERE player_id = ?1) AND (?2 IS NULL OR g.started_at >= ?2)
               AND EXISTS (SELECT 1 FROM legs l JOIN turns t ON t.leg_id = l.id WHERE l.game_id = g.id AND t.player_id = ?1)
             GROUP BY key, g.mode ORDER BY games DESC, last_played DESC"
        )))
        .bind(player)
        .bind(since)
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| {
            Ok(Variant {
                key: r.try_get("key")?,
                mode: r.try_get("mode")?,
                games: r.try_get("games")?,
                last_played: r.try_get("last_played")?,
            })
        })
        .collect()
    }

    /// Statistics of one player from games started at or after `since`, of one variant (`Variant::key`) or all.
    pub async fn stats(&self, player: &str, since: Option<DateTime<Utc>>, variant: Option<&str>) -> Result<PlayerStats, sqlx::Error> {
        // Games of the requested period and variant; every query below joins `games g`.
        let games = format!("(?2 IS NULL OR g.started_at >= ?2) AND (?3 IS NULL OR {VARIANT} = ?3)");
        // X01 turns of the player, numbered within each leg.
        let x01_turns = format!(
            "WITH t AS (
              SELECT t.*, l.game_id, l.winner_id AS leg_winner,
                     ROW_NUMBER() OVER (PARTITION BY t.leg_id ORDER BY t.turn_no) AS n,
                     (SELECT COUNT(*) FROM darts d WHERE d.turn_id = t.id) AS darts,
                     COALESCE(json_extract(g.settings_json, '$.doubleOut'), 1) AS double_out
              FROM turns t JOIN legs l ON l.id = t.leg_id JOIN games g ON g.id = l.game_id
              WHERE g.mode = 'x01' AND t.player_id = ?1 AND {games})"
        );
        let query = |sql: String| sqlx::query(sqlx::AssertSqlSafe(sql)).bind(player).bind(since).bind(variant);

        let totals = query(format!(
            "{x01_turns}
             SELECT COUNT(DISTINCT game_id) AS games,
                    COALESCE(SUM(darts), 0) AS darts, COALESCE(SUM(scored), 0) AS scored,
                    COALESCE(SUM(CASE WHEN n <= 3 THEN darts END), 0) AS f9_darts,
                    COALESCE(SUM(CASE WHEN n <= 3 THEN scored END), 0) AS f9_scored,
                    COUNT(CASE WHEN scored = 180 THEN 1 END) AS n180,
                    COUNT(CASE WHEN scored >= 140 AND scored < 180 THEN 1 END) AS n140,
                    COUNT(CASE WHEN scored >= 100 AND scored < 140 THEN 1 END) AS n100,
                    COUNT(CASE WHEN scored >= 60 AND scored < 100 THEN 1 END) AS n60,
                    COUNT(CASE WHEN scored < 60 THEN 1 END) AS n0,
                    COALESCE(MAX(scored), 0) AS highest,
                    COUNT(CASE WHEN checkout THEN 1 END) AS checkouts,
                    COUNT(CASE WHEN double_out AND score_before BETWEEN 2 AND 170
                               AND score_before NOT IN (159, 162, 163, 165, 166, 168, 169) THEN 1 END) AS chances,
                    COALESCE(MAX(CASE WHEN checkout THEN score_before END), 0) AS best_checkout
             FROM t"
        ))
        .fetch_one(&self.pool)
        .await?;

        let legs = query(format!(
            "{x01_turns}
             SELECT COUNT(DISTINCT leg_id) AS played,
                    COUNT(DISTINCT CASE WHEN leg_winner = ?1 THEN leg_id END) AS won,
                    (SELECT MIN(d) FROM (SELECT SUM(darts) AS d FROM t WHERE leg_winner = ?1 GROUP BY leg_id)) AS best_leg
             FROM t"
        ))
        .fetch_one(&self.pool)
        .await?;

        let finishes = query(format!(
            "{x01_turns}
             SELECT d.segment, COUNT(*) AS n FROM t JOIN darts d ON d.turn_id = t.id
             WHERE t.checkout AND d.dart_no = (SELECT MAX(x.dart_no) FROM darts x WHERE x.turn_id = t.id)
             GROUP BY d.segment ORDER BY n DESC, d.segment DESC"
        ))
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| Ok(SegmentCount { segment: r.try_get("segment")?, count: r.try_get("n")? }))
        .collect::<Result<_, sqlx::Error>>()?;

        let timeline = query(format!(
            "{x01_turns}
             SELECT game_id, g.started_at, SUM(darts) AS darts, SUM(scored) AS scored,
                    SUM(CASE WHEN n <= 3 THEN darts END) AS f9_darts, SUM(CASE WHEN n <= 3 THEN scored END) AS f9_scored
             FROM t JOIN games g ON g.id = t.game_id
             GROUP BY game_id ORDER BY g.started_at"
        ))
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| {
            let avg = |s: i64, d: Option<i64>| d.filter(|d| *d > 0).map(|d| s as f64 * 3.0 / d as f64).unwrap_or(0.0);
            Ok(GamePoint {
                game_id: r.try_get("game_id")?,
                started_at: r.try_get("started_at")?,
                average: avg(r.try_get("scored")?, r.try_get("darts")?),
                first9: avg(r.try_get::<Option<i64>, _>("f9_scored")?.unwrap_or(0), r.try_get("f9_darts")?),
            })
        })
        .collect::<Result<_, sqlx::Error>>()?;

        let heat = query(format!(
            "SELECT d.segment, d.ring, COUNT(*) AS n FROM darts d JOIN turns t ON t.id = d.turn_id
               JOIN legs l ON l.id = t.leg_id JOIN games g ON g.id = l.game_id
             WHERE t.player_id = ?1 AND {games} GROUP BY d.segment, d.ring"
        ))
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| Ok(HeatCell { segment: r.try_get("segment")?, ring: r.try_get("ring")?, count: r.try_get("n")? }))
        .collect::<Result<_, sqlx::Error>>()?;

        const MARK: &str = "CASE WHEN d.segment BETWEEN 15 AND 20 OR d.segment = 25 THEN d.multiplier END";
        let cricket = query(format!(
            "SELECT COUNT(DISTINCT g.id) AS games,
                    COUNT(DISTINCT l.id) AS legs,
                    COUNT(DISTINCT CASE WHEN l.winner_id = ?1 THEN l.id END) AS won,
                    COUNT(d.id) AS darts,
                    COALESCE(SUM({MARK}), 0) AS marks
             FROM games g JOIN legs l ON l.game_id = g.id JOIN turns t ON t.leg_id = l.id AND t.player_id = ?1
             LEFT JOIN darts d ON d.turn_id = t.id
             WHERE g.mode = 'cricket' AND {games}"
        ))
        .fetch_one(&self.pool)
        .await?;
        let cricket_timeline = query(format!(
            "SELECT g.id, g.started_at, COALESCE(SUM({MARK}), 0) * 3.0 / COUNT(d.id) AS mpr
             FROM games g JOIN legs l ON l.game_id = g.id JOIN turns t ON t.leg_id = l.id AND t.player_id = ?1
             JOIN darts d ON d.turn_id = t.id
             WHERE g.mode = 'cricket' AND {games}
             GROUP BY g.id, g.started_at ORDER BY g.started_at"
        ))
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| Ok(GameValue { game_id: r.try_get("id")?, started_at: r.try_get("started_at")?, value: r.try_get("mpr")? }))
        .collect::<Result<_, sqlx::Error>>()?;

        let atc_legs = format!(
            "WITH legs_of AS (
               SELECT l.id, l.game_id, g.started_at, l.winner_id,
                      (SELECT COUNT(*) FROM darts d JOIN turns t ON t.id = d.turn_id WHERE t.leg_id = l.id AND t.player_id = ?1) AS darts
               FROM legs l JOIN games g ON g.id = l.game_id
               WHERE g.mode = 'atc' AND {games} AND EXISTS (SELECT 1 FROM turns t WHERE t.leg_id = l.id AND t.player_id = ?1))"
        );
        let atc = query(format!(
            "{atc_legs}
             SELECT COUNT(DISTINCT game_id) AS games, COUNT(*) AS legs,
                    COUNT(CASE WHEN winner_id = ?1 THEN 1 END) AS won,
                    COALESCE(SUM(darts), 0) AS darts,
                    MIN(CASE WHEN winner_id = ?1 THEN darts END) AS best
             FROM legs_of"
        ))
        .fetch_one(&self.pool)
        .await?;
        let atc_timeline = query(format!(
            "{atc_legs}
             SELECT game_id, started_at, AVG(darts * 1.0) AS per_leg FROM legs_of WHERE winner_id = ?1
             GROUP BY game_id, started_at ORDER BY started_at"
        ))
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| Ok(GameValue { game_id: r.try_get("game_id")?, started_at: r.try_get("started_at")?, value: r.try_get("per_leg")? }))
        .collect::<Result<_, sqlx::Error>>()?;

        let i = |k: &str| totals.try_get::<i64, _>(k);
        Ok(PlayerStats {
            games: i("games")?,
            legs_played: legs.try_get("played")?,
            legs_won: legs.try_get("won")?,
            best_leg: legs.try_get("best_leg")?,
            darts: i("darts")?,
            scored: i("scored")?,
            first9_darts: i("f9_darts")?,
            first9_scored: i("f9_scored")?,
            n180: i("n180")?,
            n140: i("n140")?,
            n100: i("n100")?,
            checkouts: i("checkouts")?,
            checkout_chances: i("chances")?,
            best_checkout: i("best_checkout")?,
            highest_visit: i("highest")?,
            visits: [i("n0")?, i("n60")?, i("n100")?, i("n140")?, i("n180")?],
            finishes,
            timeline,
            heat,
            cricket: CricketTotals {
                games: cricket.try_get("games")?,
                legs_played: cricket.try_get("legs")?,
                legs_won: cricket.try_get("won")?,
                darts: cricket.try_get("darts")?,
                marks: cricket.try_get("marks")?,
            },
            atc: AtcTotals {
                games: atc.try_get("games")?,
                legs_played: atc.try_get("legs")?,
                legs_won: atc.try_get("won")?,
                darts: atc.try_get("darts")?,
                best_leg: atc.try_get("best")?,
            },
            cricket_timeline,
            atc_timeline,
            training: self
                .games_of(player, since, 500)
                .await?
                .into_iter()
                .filter(|g| matches!(g.mode.as_str(), "checkout" | "scoring" | "bobs27"))
                .filter(|g| variant.is_none_or(|v| v == g.mode))
                .collect(),
        })
    }

    /// Changes waiting for the remote database, one per entity, oldest first.
    pub async fn pending(&self) -> Result<Vec<OutboxItem>, sqlx::Error> {
        sqlx::query(
            "SELECT o.id, o.entity, o.entity_id, o.op FROM sync_outbox o
             WHERE o.id = (SELECT MAX(id) FROM sync_outbox x WHERE x.entity = o.entity AND x.entity_id = o.entity_id)
             ORDER BY o.id",
        )
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| {
            Ok(OutboxItem {
                id: r.try_get("id")?,
                entity: r.try_get("entity")?,
                entity_id: r.try_get("entity_id")?,
                op: r.try_get("op")?,
            })
        })
        .collect()
    }

    /// Drops the pushed change and anything older queued for the same entity.
    pub async fn pushed(&self, item: &OutboxItem) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM sync_outbox WHERE entity = ? AND entity_id = ? AND id <= ?")
            .bind(&item.entity)
            .bind(&item.entity_id)
            .bind(item.id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn pending_count(&self) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("SELECT COUNT(DISTINCT entity || ':' || entity_id) FROM sync_outbox")
            .fetch_one(&self.pool)
            .await
    }

    /// Queues every player and game, for a freshly connected remote database.
    pub async fn enqueue_all(&self) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let now = Utc::now();
        sqlx::query("DELETE FROM sync_outbox").execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO sync_outbox (entity, entity_id, op, created_at)
             SELECT 'player', id, 'upsert', ? FROM players ORDER BY created_at",
        )
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO sync_outbox (entity, entity_id, op, created_at)
             SELECT 'game', id, 'upsert', ? FROM games ORDER BY started_at",
        )
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    pub async fn clear_outbox(&self) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM sync_outbox").execute(&self.pool).await?;
        Ok(())
    }
}

/// The variant key of game `g`; see `Variant`.
const VARIANT: &str = "CASE g.mode
      WHEN 'x01' THEN 'x01-' || COALESCE(json_extract(g.settings_json, '$.start'), 501)
        || CASE WHEN json_extract(g.settings_json, '$.doubleIn') THEN '-di' ELSE '' END
        || CASE WHEN COALESCE(json_extract(g.settings_json, '$.doubleOut'), 1) THEN '-do' ELSE '-so' END
      WHEN 'cricket' THEN CASE WHEN json_extract(g.settings_json, '$.cutThroat') THEN 'cricket-ct' ELSE 'cricket' END
      WHEN 'atc' THEN CASE WHEN json_extract(g.settings_json, '$.skips') THEN 'atc-skips' ELSE 'atc' END
      ELSE g.mode END";

const SUMMARIES: &str = "SELECT g.id, g.mode, g.settings_json, g.started_at, g.finished_at, g.winner_id,
               (SELECT COUNT(*) FROM legs l WHERE l.game_id = g.id) AS legs,
               p.id AS player_id, p.name,
               (SELECT COUNT(*) FROM legs l WHERE l.game_id = g.id AND l.winner_id = p.id) AS legs_won,
               (SELECT COALESCE(SUM(t.scored), 0) FROM turns t JOIN legs l ON l.id = t.leg_id
                 WHERE l.game_id = g.id AND t.player_id = p.id) AS scored,
               (SELECT COUNT(*) FROM turns t JOIN legs l ON l.id = t.leg_id
                 WHERE l.game_id = g.id AND t.player_id = p.id) AS turns,
               (SELECT COUNT(*) FROM darts d JOIN turns t ON t.id = d.turn_id JOIN legs l ON l.id = t.leg_id
                 WHERE l.game_id = g.id AND t.player_id = p.id) AS darts
             FROM ({games}) g
             JOIN game_players gp ON gp.game_id = g.id
             JOIN players p ON p.id = gp.player_id
             ORDER BY g.started_at DESC, g.id, gp.seat";

fn player_row(r: &sqlx::sqlite::SqliteRow) -> Result<Player, sqlx::Error> {
    Ok(Player {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        created_at: r.try_get("created_at")?,
        archived_at: r.try_get("archived_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{AtcTotals, CricketTotals, DartRecord};

    fn dart(segment: i32, ring: &str, points: i32) -> DartRecord {
        DartRecord { segment, ring: ring.into(), points }
    }

    fn game(players: &[&Player], legs: usize) -> GameRecord {
        let ids: Vec<String> = players.iter().map(|p| p.id.clone()).collect();
        GameRecord {
            id: new_id(),
            mode: "x01".into(),
            settings: serde_json::json!({ "start": 501, "doubleOut": true }),
            started_at: Utc::now(),
            finished_at: None,
            winner_id: None,
            players: ids.clone(),
            legs: (0..legs)
                .map(|n| LegRecord {
                    set_no: 1,
                    leg_no: n as i32 + 1,
                    starter_id: Some(ids[0].clone()),
                    winner_id: Some(ids[0].clone()),
                    turns: vec![TurnRecord {
                        player_id: ids[0].clone(),
                        turn_no: 1,
                        target: None,
                        score_before: 501,
                        scored: 140,
                        bust: false,
                        checkout: false,
                        darts: vec![dart(20, "triple", 60), dart(20, "triple", 60), dart(20, "outer", 20)],
                    }],
                })
                .collect(),
        }
    }

    #[tokio::test]
    async fn players_are_found_by_name_ignoring_case() {
        let db = Local::memory().await.unwrap();
        let a = db.player_named("Marek").await.unwrap();
        let b = db.player_named(" marek ").await.unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(db.players().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn saving_replaces_the_game_and_round_trips() {
        let db = Local::memory().await.unwrap();
        let p = db.player_named("Ala").await.unwrap();
        let mut g = game(&[&p], 1);
        db.save_game(&g).await.unwrap();
        g.legs = game(&[&p], 2).legs;
        g.finished_at = Some(Utc::now());
        g.winner_id = Some(p.id.clone());
        db.save_game(&g).await.unwrap();

        let loaded = db.load_game(&g.id).await.unwrap().unwrap();
        assert_eq!(loaded.legs, g.legs);
        assert_eq!(loaded.winner_id, g.winner_id);
        let turns: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM turns").fetch_one(&db.pool).await.unwrap();
        assert_eq!(turns, 2);
    }

    #[tokio::test]
    async fn summaries_total_per_player() {
        let db = Local::memory().await.unwrap();
        let a = db.player_named("Ala").await.unwrap();
        let b = db.player_named("Bob").await.unwrap();
        db.save_game(&game(&[&a, &b], 2)).await.unwrap();
        let games = db.games(10).await.unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].legs, 2);
        let ala = &games[0].players[0];
        assert_eq!((ala.legs_won, ala.scored, ala.darts, ala.turns), (2, 280, 6, 2));
        assert_eq!(games[0].players[1].darts, 0);
    }

    #[tokio::test]
    async fn outbox_collapses_changes_and_only_tracks_when_enabled() {
        let db = Local::memory().await.unwrap();
        let p = db.player_named("Ala").await.unwrap();
        let g = game(&[&p], 1);
        db.save_game(&g).await.unwrap();
        assert!(db.pending().await.unwrap().is_empty());

        db.set_tracking(true);
        db.save_game(&g).await.unwrap();
        db.save_game(&g).await.unwrap();
        let pending = db.pending().await.unwrap();
        assert_eq!(pending.len(), 1);
        db.pushed(&pending[0]).await.unwrap();
        assert_eq!(db.pending_count().await.unwrap(), 0);

        db.enqueue_all().await.unwrap();
        let all = db.pending().await.unwrap();
        assert_eq!(all.iter().map(|i| i.entity.as_str()).collect::<Vec<_>>(), ["player", "game"]);

        db.delete_game(&g.id).await.unwrap();
        assert_eq!(db.pending().await.unwrap().last().unwrap().op, "delete");
    }

    #[tokio::test]
    async fn stats_cover_x01_totals_heat_and_training() {
        let db = Local::memory().await.unwrap();
        let a = db.player_named("Ala").await.unwrap();
        let b = db.player_named("Bob").await.unwrap();
        let mut g = game(&[&a, &b], 2);
        g.legs[1].turns.push(TurnRecord {
            player_id: a.id.clone(),
            turn_no: 2,
            target: None,
            score_before: 40,
            scored: 40,
            bust: false,
            checkout: true,
            darts: vec![dart(20, "double", 40)],
        });
        db.save_game(&g).await.unwrap();
        let mut drill = game(&[&a], 1);
        drill.mode = "bobs27".into();
        db.save_game(&drill).await.unwrap();

        let st = db.stats(&a.id, None, None).await.unwrap();
        // The drill's darts count for the heat map only.
        assert_eq!((st.games, st.legs_played, st.legs_won, st.best_leg), (1, 2, 2, Some(3)));
        assert_eq!((st.darts, st.scored, st.n140, st.n100), (7, 320, 2, 0));
        assert_eq!((st.first9_darts, st.first9_scored), (7, 320));
        assert_eq!((st.checkouts, st.checkout_chances, st.best_checkout), (1, 1, 40));
        assert_eq!(st.timeline.len(), 1);
        assert!((st.timeline[0].average - 320.0 * 3.0 / 7.0).abs() < 1e-9);
        let t20 = st.heat.iter().find(|h| h.segment == 20 && h.ring == "triple").unwrap();
        assert_eq!(t20.count, 6);
        assert_eq!(st.training.len(), 1);
        assert_eq!(st.cricket.games, 0);
        assert_eq!(db.stats(&b.id, None, None).await.unwrap().darts, 0);
        let later = db.stats(&a.id, Some(Utc::now() + chrono::Duration::hours(1)), None).await.unwrap();
        assert_eq!((later.darts, later.heat.len(), later.training.len()), (0, 0, 0));
        let recent = db.stats(&a.id, Some(Utc::now() - chrono::Duration::hours(1)), None).await.unwrap();
        assert_eq!((recent.darts, recent.training.len()), (7, 1));
    }

    #[tokio::test]
    async fn stats_for_cricket_and_around_the_clock() {
        let db = Local::memory().await.unwrap();
        let a = db.player_named("Ala").await.unwrap();
        let mut cricket = game(&[&a], 1);
        cricket.mode = "cricket".into();
        // T20 T20 20↑: 7 marks; plus a miss on 1 in a second turn.
        cricket.legs[0].turns.push(TurnRecord {
            player_id: a.id.clone(),
            turn_no: 2,
            target: None,
            score_before: 0,
            scored: 0,
            bust: false,
            checkout: false,
            darts: vec![dart(1, "outer", 1)],
        });
        db.save_game(&cricket).await.unwrap();
        let mut atc = game(&[&a], 2);
        atc.mode = "atc".into();
        atc.legs[1].winner_id = None;
        db.save_game(&atc).await.unwrap();

        let st = db.stats(&a.id, None, None).await.unwrap();
        assert_eq!(st.cricket, CricketTotals { games: 1, legs_played: 1, legs_won: 1, darts: 4, marks: 7 });
        assert_eq!(st.atc, AtcTotals { games: 1, legs_played: 2, legs_won: 1, darts: 6, best_leg: Some(3) });
        assert_eq!(st.games, 0);
        assert!(st.training.is_empty());
    }

    #[tokio::test]
    async fn stats_split_by_variant() {
        let db = Local::memory().await.unwrap();
        let a = db.player_named("Ala").await.unwrap();
        let mut g501 = game(&[&a], 2);
        g501.legs[1].turns[0].darts = vec![dart(20, "triple", 60), dart(20, "triple", 60), dart(20, "triple", 60)];
        g501.legs[1].turns[0].scored = 180;
        g501.legs[1].turns.push(TurnRecord {
            player_id: a.id.clone(),
            turn_no: 2,
            target: None,
            score_before: 32,
            scored: 32,
            bust: false,
            checkout: true,
            darts: vec![dart(16, "double", 32)],
        });
        db.save_game(&g501).await.unwrap();
        let mut g301 = game(&[&a], 1);
        g301.settings = serde_json::json!({ "start": 301, "doubleIn": true, "doubleOut": false });
        db.save_game(&g301).await.unwrap();
        let mut ct = game(&[&a], 1);
        ct.mode = "cricket".into();
        ct.settings = serde_json::json!({ "legsToWin": 1, "cutThroat": true });
        db.save_game(&ct).await.unwrap();
        let mut drill = game(&[&a], 1);
        drill.mode = "scoring".into();
        db.save_game(&drill).await.unwrap();

        let keys: Vec<(String, i64)> = db.variants(&a.id, None).await.unwrap().into_iter().map(|v| (v.key, v.games)).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(
            sorted,
            [("cricket-ct", 1), ("scoring", 1), ("x01-301-di-so", 1), ("x01-501-do", 1)].map(|(k, n)| (k.to_string(), n))
        );

        let all = db.stats(&a.id, None, None).await.unwrap();
        assert_eq!((all.games, all.legs_played, all.training.len()), (2, 3, 1));
        let s501 = db.stats(&a.id, None, Some("x01-501-do")).await.unwrap();
        assert_eq!((s501.games, s501.legs_played, s501.n180, s501.highest_visit), (1, 2, 1, 180));
        assert_eq!(s501.visits, [1, 0, 0, 1, 1]);
        assert_eq!(s501.finishes, vec![SegmentCount { segment: 16, count: 1 }]);
        assert!(s501.training.is_empty() && s501.cricket.games == 0);
        // The heat map follows the variant: three T20 in each 501 leg, plus D16.
        assert_eq!(s501.heat.iter().map(|h| h.count).sum::<i64>(), 7);
        let cricket = db.stats(&a.id, None, Some("cricket-ct")).await.unwrap();
        assert_eq!((cricket.games, cricket.cricket.games, cricket.cricket_timeline.len()), (0, 1, 1));
        assert!((cricket.cricket_timeline[0].value - 7.0).abs() < 1e-9);
        let scoring = db.stats(&a.id, None, Some("scoring")).await.unwrap();
        assert_eq!((scoring.games, scoring.training.len()), (0, 1));
    }

    #[tokio::test]
    async fn import_adds_only_what_is_missing_and_queues_nothing() {
        let here = Local::memory().await.unwrap();
        let there = Local::memory().await.unwrap();
        let a = there.player_named("Ala").await.unwrap();
        let g = game(&[&a], 1);
        there.save_game(&g).await.unwrap();

        here.set_tracking(true);
        let first = here.import(&[a.clone()], &[g.clone()]).await.unwrap();
        assert_eq!(first, Imported { players: 1, games: 1 });
        assert_eq!(here.load_game(&g.id).await.unwrap().unwrap().legs, g.legs);
        assert_eq!(here.pending_count().await.unwrap(), 0);
        assert_eq!(here.import(&[a], &[g]).await.unwrap(), Imported::default());
    }
}
