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
    sqlx::query("DELETE FROM later_feature")
        .execute(&runtime)
        .await
        .unwrap();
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
