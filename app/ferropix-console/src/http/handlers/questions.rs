// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The messages that may be about another patient.
//!
//! `GET /questions` lists the questions, `GET /questions/{question}` shows both persons, and
//! `POST /questions/{question}/answer` and `/undo` post what a steward says with the reason
//! and the version the page read. Both answer JSON, so a refusal such as `409` shows in place.
//! The list also holds the open questions about whose a pseudonym is, which
//! `POST /questions/pseudonyms/{question}/answer` answers.

use ferropix_operator_api::pseudonym::{Place, PlaceAnswer, PlaceAnswered, PseudonymQuestions};
use ferropix_operator_api::question::{Answer, Answered, PAGE, Question, Questions, Undo, Verdict};
use http::Method;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde::Serialize;
use uuid::Uuid;

use crate::http::handlers::{Page, answered, filter_word, refused, route_id};
use crate::pix::{AccessToken, Pix};
use crate::views::operator::Steward;

/// The list's filters, from the address.
#[laravel::query]
#[derive(Debug)]
pub struct QuestionsQuery {
    /// The answered questions, in place of the open ones.
    #[default = false]
    pub answered: bool,
    /// The questions about a pseudonym an act has just left, separated by commas, in place of all.
    pub asked: Option<String>,
    /// The page, from 1.
    pub page: Option<u32>,
    /// The questions a page holds: 25, 50 or 100.
    pub size: Option<u32>,
}

/// An answer as the page posts it.
#[laravel::input]
#[derive(Debug)]
pub struct AnswerForm {
    /// `one-patient`, `another-patient` or `neither`.
    pub verdict: String,
    /// The version of the record the page read.
    pub version: i32,
    /// The last message the page read.
    pub message: String,
    /// Why.
    pub reason: String,
}

/// Whose a pseudonym is, as the page posts it.
#[laravel::input]
#[derive(Debug)]
pub struct PlaceForm {
    /// `first`, `second` or `neither`.
    pub whose: String,
    /// Why.
    pub reason: String,
}

/// An undo as the page posts it.
#[laravel::input]
#[derive(Debug)]
pub struct UndoForm {
    /// The version of the record the page read.
    pub version: i32,
    /// Why.
    pub reason: String,
}

/// The filters the page draws back into its controls.
#[derive(Debug, Serialize)]
struct Filters {
    answered: bool,
    /// Whether the questions about a pseudonym are those an act has just left alone.
    asked: bool,
    page: u32,
    size: u32,
}

/// Reads `page` of the questions.
async fn listed(
    pix: &Pix,
    token: &AccessToken,
    page: Page,
    answered: bool,
) -> laravel::Result<Questions> {
    let mut asked = page.asked();
    asked.push(("answered", answered.to_string()));
    pix.read::<Questions>(token, &["operator", "questions"], &asked)
        .await
        .map_err(|error| refused(&error))
}

/// `GET /questions`: one page of the questions, the last one for a page past the end.
///
/// # Errors
/// Fails with `422` for a page size the pager does not offer, and with the status of a
/// refused read.
pub async fn index(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let query: QuestionsQuery = request.query().await?;
    let mut page = Page::of(query.page, query.size.or(Some(PAGE)))?;
    let mut questions = listed(&pix, &token, page, query.answered).await?;
    // An answer can empty the last page.
    if questions.rows.is_empty() && questions.total > 0 {
        page = page.last(questions.total);
        questions = listed(&pix, &token, page, query.answered).await?;
    }
    let filters = Filters {
        answered: query.answered,
        asked: query.asked.is_some(),
        page: page.number,
        size: page.size,
    };
    let asked: Vec<(&str, String)> = query.asked.map(|ids| ("ids", ids)).into_iter().collect();
    let mut pseudonyms = pix
        .read::<PseudonymQuestions>(&token, &["operator", "pseudonyms", "questions"], &asked)
        .await
        .map_err(|error| refused(&error))?;
    if query.answered {
        pseudonyms.rows = Vec::new();
    } else {
        pseudonyms.answered = Vec::new();
    }
    let props = props! {
        questions => questions,
        pseudonyms => pseudonyms,
        filters => filters,
    };
    Ok(inertia::render("Questions/Index", props).into_response())
}

/// `GET /questions/{question}`: both persons, with what waits.
///
/// # Errors
/// Fails with `404` for a path that is no question id, and with the status of a refused read.
pub async fn show(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "question")?;
    let question = pix
        .read::<Question>(&token, &["operator", "questions", &id], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render("Questions/Show", props! { question => question }).into_response())
}

/// `POST /questions/{question}/answer`: gives the answer, and answers what it did as JSON.
///
/// # Errors
/// Fails with `404` for a path that is no question id, `422` for an unknown verdict, and with
/// the status of a refused answer.
pub async fn answer(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "question")?;
    let form: AnswerForm = request.parse()?;
    let body = Answer {
        verdict: filter_word::<Verdict>(Some(&form.verdict))?.or_abort(422)?,
        version: form.version,
        message: form.message,
        reason: form.reason.trim().to_owned(),
    };
    let path = ["operator", "questions", &id, "answer"];
    let made = pix.send::<_, Answered>(Method::POST, &token, &path, &body);
    answered(made.await)
}

/// `POST /questions/pseudonyms/{question}/answer`: says whose a pseudonym is, and answers what
/// it did as JSON.
///
/// # Errors
/// Fails with `404` for a path that is no question id, `422` for an unknown answer, and with
/// the status of a refused answer.
pub async fn place(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "question")?;
    let form: PlaceForm = request.parse()?;
    let whose = filter_word::<Place>(Some(&form.whose))?.or_abort(422)?;
    if let Place::Other(person) = &whose {
        Uuid::try_parse(person).ok().or_abort(422)?;
    }
    let body = PlaceAnswer {
        whose,
        reason: form.reason.trim().to_owned(),
    };
    let path = ["operator", "pseudonyms", "questions", &id, "answer"];
    let made = pix.send::<_, PlaceAnswered>(Method::POST, &token, &path, &body);
    answered(made.await)
}

/// `POST /questions/{question}/undo`: takes the answer back, and answers what it did as JSON.
///
/// # Errors
/// Fails with `404` for a path that is no question id, and with the status of a refused undo.
pub async fn undo(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "question")?;
    let form: UndoForm = request.parse()?;
    let body = Undo {
        version: form.version,
        reason: form.reason.trim().to_owned(),
    };
    let path = ["operator", "questions", &id, "undo"];
    let made = pix.send::<_, Answered>(Method::POST, &token, &path, &body);
    answered(made.await)
}
