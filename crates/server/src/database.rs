use haksul_domain::{Answer, Citation, Field, Question};
use sqlx::PgPool;
use uuid::Uuid;

pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("../../migrations").run(pool).await
}

pub async fn list_fields(pool: &PgPool) -> Result<Vec<Field>, sqlx::Error> {
    let rows = sqlx::query_as::<_, (Uuid, String, String)>(
        "SELECT id, name, slug FROM fields ORDER BY name ASC",
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(id, name, slug)| Field { id, name, slug })
        .collect())
}

pub async fn list_questions(pool: &PgPool) -> Result<Vec<Question>, sqlx::Error> {
    let rows = sqlx::query_as::<
        _,
        (Uuid, Uuid, Option<Uuid>, String, String, i32, i32, i32),
    >(
        r#"SELECT id, author_id, field_id, title, body, answer_count,
                  citation_count, upvote_count
           FROM questions
           ORDER BY created_at DESC"#,
    )
    .fetch_all(pool)
    .await?;

    Ok(rows.into_iter().map(question_from_row).collect())
}

pub async fn get_question(pool: &PgPool, id: Uuid) -> Result<Option<Question>, sqlx::Error> {
    let row = sqlx::query_as::<
        _,
        (Uuid, Uuid, Option<Uuid>, String, String, i32, i32, i32),
    >(
        r#"SELECT id, author_id, field_id, title, body, answer_count,
                  citation_count, upvote_count
           FROM questions WHERE id = $1"#,
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(question_from_row))
}

pub async fn list_answers(pool: &PgPool, question_id: Uuid) -> Result<Vec<Answer>, sqlx::Error> {
    let rows = sqlx::query_as::<_, (Uuid, Uuid, Uuid, String, i32)>(
        r#"SELECT id, question_id, author_id, body, upvote_count
           FROM answers WHERE question_id = $1
           ORDER BY created_at ASC"#,
    )
    .bind(question_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(id, question_id, author_id, body, upvote_count)| Answer {
            id,
            question_id,
            author_id,
            body,
            upvote_count,
        })
        .collect())
}

pub async fn list_citations(pool: &PgPool, answer_id: Uuid) -> Result<Vec<Citation>, sqlx::Error> {
    let rows = sqlx::query_as::<_, (Uuid, Uuid, String, String, Option<String>, Option<String>)>(
        r#"SELECT id, answer_id, title, url, authors, published_at
           FROM citations WHERE answer_id = $1
           ORDER BY created_at ASC"#,
    )
    .bind(answer_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(
            |(id, answer_id, title, url, authors, published_at)| Citation {
                id,
                answer_id,
                title,
                url,
                authors,
                published_at,
            },
        )
        .collect())
}

fn question_from_row(
    (id, author_id, field_id, title, body, answer_count, citation_count, upvote_count): (
        Uuid,
        Uuid,
        Option<Uuid>,
        String,
        String,
        i32,
        i32,
        i32,
    ),
) -> Question {
    Question {
        id,
        author_id,
        field_id,
        title,
        body,
        answer_count,
        citation_count,
        upvote_count,
    }
}
