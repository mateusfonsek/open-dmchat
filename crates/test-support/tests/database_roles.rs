//! The runtime role of api and worker cannot switch row-level security off
//! (ADR-0008): the migrator role owns the schema, the runtime role only reads
//! and writes rows.

use sqlx::PgPool;

/// Tables with forced row-level security, i.e. the tenant tables.
async fn forced_rls_tables(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT relname::text FROM pg_class
         WHERE relnamespace = 'public'::regnamespace AND relkind = 'r'
           AND relrowsecurity AND relforcerowsecurity
         ORDER BY relname",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn runtime_role_owns_nothing_and_cannot_create_objects(pool: PgPool) {
    let runtime = dmchat_db::testing::runtime_pool(&pool).await;

    let (role, owned): (String, i64) = sqlx::query_as(
        "SELECT current_user::text,
                (SELECT count(*) FROM pg_class WHERE relowner = current_user::regrole)
                + (SELECT count(*) FROM pg_namespace WHERE nspowner = current_user::regrole)
                + (SELECT count(*) FROM pg_proc WHERE proowner = current_user::regrole)",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(role, dmchat_db::RUNTIME_ROLE);
    assert_eq!(owned, 0, "the runtime role owns database objects");

    for ddl in [
        "CREATE TABLE intruder (id int)",
        "CREATE FUNCTION intruder() RETURNS int LANGUAGE sql AS 'SELECT 1'",
    ] {
        let err = sqlx::query(ddl).execute(&runtime).await.unwrap_err();
        assert!(
            err.to_string().contains("permission denied"),
            "{ddl}: {err}"
        );
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn runtime_role_cannot_disable_or_unforce_rls(pool: PgPool) {
    let runtime = dmchat_db::testing::runtime_pool(&pool).await;
    let tables = forced_rls_tables(&pool).await;
    assert!(tables.iter().any(|t| t == "automation"), "{tables:?}");

    for table in &tables {
        for change in ["NO FORCE ROW LEVEL SECURITY", "DISABLE ROW LEVEL SECURITY"] {
            let err = sqlx::query(&format!("ALTER TABLE {table} {change}"))
                .execute(&runtime)
                .await
                .unwrap_err();
            assert!(
                err.to_string().contains("must be owner"),
                "{table} {change}: {err}"
            );
        }
    }
    let policies: Vec<(String, String)> =
        sqlx::query_as("SELECT policyname::text, tablename::text FROM pg_policies")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(!policies.is_empty());
    for (policy, table) in policies {
        let err = sqlx::query(&format!("DROP POLICY {policy} ON {table}"))
            .execute(&runtime)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("must be owner"), "{policy}: {err}");
    }
    assert_eq!(forced_rls_tables(&pool).await, tables);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn runtime_role_cannot_rewrite_the_migration_history(pool: PgPool) {
    let runtime = dmchat_db::testing::runtime_pool(&pool).await;
    let err = sqlx::query("DELETE FROM _sqlx_migrations")
        .execute(&runtime)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn tables_of_later_migrations_are_usable_by_the_runtime_role(pool: PgPool) {
    // What a future migration does, run as the migrator role.
    sqlx::query("CREATE TABLE later_feature (id bigserial PRIMARY KEY, note text NOT NULL)")
        .execute(&pool)
        .await
        .unwrap();

    let runtime = dmchat_db::testing::runtime_pool(&pool).await;
    sqlx::query("INSERT INTO later_feature (note) VALUES ('a')")
        .execute(&runtime)
        .await
        .unwrap();
    sqlx::query("UPDATE later_feature SET note = 'b'")
        .execute(&runtime)
        .await
        .unwrap();
    let note: String = sqlx::query_scalar("SELECT note FROM later_feature")
        .fetch_one(&runtime)
        .await
        .unwrap();
    assert_eq!(note, "b");
    // DELETE must be granted explicitly by the migration that needs it.
    let err = sqlx::query("DELETE FROM later_feature")
        .execute(&runtime)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn api_and_worker_refuse_the_migrator_role(pool: PgPool) {
    let migrator = pool.connect_options().as_ref().clone();
    let err = dmchat_db::connect_with(migrator).await.unwrap_err();
    assert!(err.to_string().contains("runtime role"), "{err}");
}

#[sqlx::test(migrations = false)]
async fn api_and_worker_refuse_an_unmigrated_database(pool: PgPool) {
    let runtime = pool
        .connect_options()
        .as_ref()
        .clone()
        .username(dmchat_db::RUNTIME_ROLE)
        .password(dmchat_db::testing::DEV_RUNTIME_PASSWORD);
    let err = dmchat_db::connect_with(runtime).await.unwrap_err();
    assert!(err.to_string().contains("run the migrate command"), "{err}");
}

/// Row privileges of the runtime role on every table. A new table, or a
/// change of privileges, must be reviewed here: grant DELETE only where the
/// runtime deletes rows.
#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn runtime_privileges_per_table_are_the_reviewed_ones(pool: PgPool) {
    const RW: &str = "SELECT,INSERT,UPDATE";
    const RWD: &str = "SELECT,INSERT,UPDATE,DELETE";
    let expected = [
        ("_sqlx_migrations", "SELECT"),
        ("access_session", RWD),
        ("account", RW),
        ("app_throttle", RW),
        ("automation", RWD),
        ("business_connection", RW),
        ("channel_account", RW),
        ("comment_event", RW),
        ("contact", RW),
        ("contact_identity", RW),
        ("flow_version", RW),
        ("job", RWD),
        ("message_event", RW),
        ("outbound_message", RWD),
        ("raw_event", RWD),
        ("run", RWD),
        ("sent_message", RWD),
        ("session", RWD),
        ("step_execution", RW),
        ("template", RW),
        ("trigger", RWD),
    ];
    let actual: Vec<(String, String)> = sqlx::query_as(
        "SELECT c.relname::text,
                coalesce(string_agg(p, ',' ORDER BY o), '')
         FROM pg_class c
         LEFT JOIN unnest(ARRAY['SELECT', 'INSERT', 'UPDATE', 'DELETE', 'TRUNCATE',
                                'REFERENCES', 'TRIGGER']) WITH ORDINALITY AS t(p, o)
                ON has_table_privilege($1, c.oid, p)
         WHERE c.relnamespace = 'public'::regnamespace AND c.relkind IN ('r', 'p')
         GROUP BY c.relname ORDER BY c.relname",
    )
    .bind(dmchat_db::RUNTIME_ROLE)
    .fetch_all(&pool)
    .await
    .unwrap();
    let expected: Vec<(String, String)> = expected
        .iter()
        .map(|(t, p)| (t.to_string(), p.to_string()))
        .collect();
    assert_eq!(actual, expected);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn runtime_role_cannot_delete_accounts_even_in_the_identity_context(pool: PgPool) {
    let runtime = dmchat_db::testing::runtime_pool(&pool).await;
    for table in ["account", "channel_account"] {
        let mut tx = runtime.begin().await.unwrap();
        sqlx::query("SET LOCAL app.identity_system = 'on'")
            .execute(&mut *tx)
            .await
            .unwrap();
        let err = sqlx::query(&format!("DELETE FROM {table}"))
            .execute(&mut *tx)
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("permission denied"),
            "{table}: {err}"
        );
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn api_and_worker_refuse_a_runtime_role_with_truncate(pool: PgPool) {
    sqlx::query("GRANT TRUNCATE ON sent_message TO dmchat_app")
        .execute(&pool)
        .await
        .unwrap();
    let runtime = pool
        .connect_options()
        .as_ref()
        .clone()
        .username(dmchat_db::RUNTIME_ROLE)
        .password(dmchat_db::testing::DEV_RUNTIME_PASSWORD);
    let err = dmchat_db::connect_with(runtime).await.unwrap_err();
    assert!(err.to_string().contains("TRUNCATE"), "{err}");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn api_and_worker_refuse_a_role_that_can_assume_an_owner(pool: PgPool) {
    // Roles are shared by the whole cluster: use throwaway ones.
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let (owner, member) = (
        format!("test_owner_{suffix}"),
        format!("test_member_{suffix}"),
    );
    sqlx::raw_sql(&format!(
        "CREATE ROLE {owner};
         CREATE ROLE {member} LOGIN PASSWORD 'dmchat';
         GRANT {owner} TO current_user;
         GRANT {owner} TO {member} WITH INHERIT FALSE, SET TRUE;
         GRANT CREATE ON SCHEMA public TO {owner};
         CREATE TABLE owned_elsewhere (id int);
         ALTER TABLE owned_elsewhere OWNER TO {owner};"
    ))
    .execute(&pool)
    .await
    .unwrap();

    let options = pool
        .connect_options()
        .as_ref()
        .clone()
        .username(&member)
        .password("dmchat");
    let err = dmchat_db::connect_with(options).await.unwrap_err();

    sqlx::raw_sql(&format!(
        "DROP TABLE owned_elsewhere; REVOKE CREATE ON SCHEMA public FROM {owner};
         DROP ROLE {member}; DROP ROLE {owner};"
    ))
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        err.to_string().contains("owner of database objects"),
        "{err}"
    );
}
