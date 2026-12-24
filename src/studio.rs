//! 应用服务门面：界面通过这里的类型化方法读写项目，不直接接触 SQL、凭据或模型调用。

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    ai::{
        gateway::{test_provider, AiGateway, ProviderGateway},
        settings::{
            load_provider_settings, save_provider_settings, AiProviderKind,
            AiProviderSettingsDraft, AiProviderSettingsView, SecretStore,
        },
    },
    db::{
        app_state::AppState,
        backup::{list_backups, Backup},
        migrations::current_schema_version,
    },
    domain::{
        axiom::{Axiom, AxiomDraft, AxiomRepository},
        chapter::{Chapter, ChapterRepository, Resolution},
        character::{Character, CharacterDraft, CharacterRepository},
        check_waiver::{CheckWaiver, CheckWaiverRepository},
        entry::{Entry, EntryDraft, EntryRepository},
        event::{Event, EventDraft, EventParticipantDraft, EventRepository},
        object_ref::{FieldLink, ObjectRef},
        project::{Project, ProjectDraft, ProjectRepository},
        proposal::{Proposal, ProposalContent, ProposalRepository, ProposalStatus},
        relation::{EntityRef, Relation, RelationDraft, RelationRepository},
        state_change::{ChangeKind, StateChange, StateChangeRepository},
    },
    services::{
        assistant::{
            build_assistant_messages, build_project_context, build_simulation_messages,
            ContextQuery, ProjectContext,
        },
        batch::{
            change_objects, delete_object, restore_object, undo_change, BatchChange, BatchUndo,
        },
        chapter_check::{
            chapter_segments, check_scope, CheckOutcome, CheckScope, Materials, SegmentCheck,
        },
        chapters::{arrange_chapter, chapter_body, review_chapters, split_chapters, ChapterReview},
        documents::{read_document, read_pasted},
        extraction::extraction_batches,
        history::{
            link_field, list_versions, restore_version, revert_edit, write_object, ObjectContent,
            ObjectEdit, ObjectSnapshot, ObjectVersion, VersionSource,
        },
        import_export::{export_project, import_project, ProjectArchive},
        jobs::{self, AiJob, AiJobDraft, AiJobLog, JobInput},
        library::{list_deleted, load_project_snapshot, DeletedObject, LibraryProjectSnapshot},
        prompts::{
            copy_prompt_template, delete_prompt_template, list_prompt_templates,
            reset_builtin_prompt_templates, save_prompt_template, PromptTemplate,
            PromptTemplateDraft,
        },
        proposals::{accept, jot, propose, revise, split, undo_accept, AcceptUndo, ImportReport},
        rag::{
            chunks_requiring_embedding, embedding_index_status, index_project_chunks,
            load_vector_candidates_for_model, rank_vector_candidates, upsert_embedding,
            RagIndexStatus, VectorMatch,
        },
        relation_workspace::{relation_suggestions, RelationSuggestion},
        sample::create_sample_project,
        search::{semantic_search_results, SearchResult},
        timeline::{arrange_event, remove_change, save_change, Slot},
    },
};

/// 旧设定从哪里来。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportSource {
    Text(String),
    Files(Vec<PathBuf>),
}

const PREFERENCES_FILE: &str = "preferences.json";
const CHUNK_CHARS: usize = 800;
const EMBEDDING_BATCH: usize = 32;
const SEMANTIC_LIMIT: usize = 12;
/// 低于该相似度的向量命中多为噪声，不进入搜索结果和上下文。
const SEMANTIC_MIN_SCORE: f32 = 0.3;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub theme: ThemePreference,
    pub last_project_id: Option<String>,
    /// 最近打开的对象，从新到旧，不分项目。
    pub recent: Vec<EntityRef>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostics {
    pub data_dir: String,
    pub schema_version: i64,
    pub database_bytes: u64,
}

pub struct Studio {
    state: AppState,
    data_dir: PathBuf,
    config_dir: PathBuf,
    secrets: Arc<dyn SecretStore>,
    gateway: Arc<dyn AiGateway>,
    /// 任务逐个执行，持锁者即当前运行的任务。
    executor: Mutex<()>,
    cancelled_jobs: Mutex<HashSet<String>>,
}

impl Studio {
    pub fn open(
        data_dir: PathBuf,
        config_dir: PathBuf,
        secrets: Arc<dyn SecretStore>,
    ) -> Result<Self, String> {
        let gateway = ProviderGateway::new(
            config_dir.clone(),
            data_dir.join("ai-workspace"),
            secrets.clone(),
        );
        Self::open_with_gateway(data_dir, config_dir, secrets, Arc::new(gateway))
    }

    pub fn open_with_gateway(
        data_dir: PathBuf,
        config_dir: PathBuf,
        secrets: Arc<dyn SecretStore>,
        gateway: Arc<dyn AiGateway>,
    ) -> Result<Self, String> {
        let state = AppState::initialize(data_dir.clone())
            .map_err(|error| format!("打开项目数据库失败：{error}"))?;
        state.with_transaction(jobs::fail_interrupted_jobs)?;
        Ok(Self {
            state,
            data_dir,
            config_dir,
            secrets,
            gateway,
            executor: Mutex::new(()),
            cancelled_jobs: Mutex::new(HashSet::new()),
        })
    }

    // ---- 项目 ----

    pub fn projects(&self) -> Result<Vec<Project>, String> {
        self.read(|connection| ProjectRepository::new(connection).list_active())
    }

    pub fn archived_projects(&self) -> Result<Vec<Project>, String> {
        self.read(|connection| ProjectRepository::new(connection).list_archived())
    }

    pub fn save_project(&self, id: Option<&str>, draft: ProjectDraft) -> Result<Project, String> {
        let draft = ProjectDraft {
            name: required(&draft.name, "请填写项目名称")?,
            description: draft.description.trim().into(),
        };
        self.write(|connection| {
            let projects = ProjectRepository::new(connection);
            match id {
                Some(id) => projects.update(id, draft),
                None => projects.create(draft),
            }
        })
    }

    pub fn create_sample_project(&self) -> Result<Project, String> {
        self.write(create_sample_project)
    }

    pub fn archive_project(&self, id: &str) -> Result<(), String> {
        self.write(|connection| ProjectRepository::new(connection).archive(id))
    }

    pub fn unarchive_project(&self, id: &str) -> Result<(), String> {
        self.write(|connection| ProjectRepository::new(connection).unarchive(id))
    }

    pub fn snapshot(&self, project_id: &str) -> Result<LibraryProjectSnapshot, String> {
        self.read(|connection| load_project_snapshot(connection, project_id))
    }

    // ---- 资料 ----

    pub fn save_entry(&self, id: Option<&str>, mut draft: EntryDraft) -> Result<Entry, String> {
        draft.title = required(&draft.title, "请填写标题")?;
        self.save_object(id, ObjectContent::Entry(draft), &[], |connection, id| {
            EntryRepository::new(connection).get(id)
        })
    }

    pub fn save_character(
        &self,
        id: Option<&str>,
        mut draft: CharacterDraft,
        links: &[FieldLink],
    ) -> Result<Character, String> {
        draft.name = required(&draft.name, "请填写姓名")?;
        let content = ObjectContent::Character(draft);
        self.save_object(id, content, links, |connection, id| {
            CharacterRepository::new(connection).get(id)
        })
    }

    /// 事件带来的变化单独编辑，见 [`Studio::save_change`]，这里保持原样。
    pub fn save_event(
        &self,
        id: Option<&str>,
        mut draft: EventDraft,
        participants: Vec<EventParticipantDraft>,
        links: &[FieldLink],
    ) -> Result<Event, String> {
        draft.title = required(&draft.title, "请填写标题")?;
        let changes = match id {
            Some(id) => {
                self.read(|connection| StateChangeRepository::new(connection).list_event(id))?
            }
            None => Vec::new(),
        };
        let content = ObjectContent::Event(draft, participants, changes);
        self.save_object(id, content, links, |connection, id| {
            EventRepository::new(connection).get(id)
        })
    }

    pub fn save_axiom(
        &self,
        id: Option<&str>,
        mut draft: AxiomDraft,
        links: &[FieldLink],
    ) -> Result<Axiom, String> {
        draft.subject = required(&draft.subject, "请填写主语")?;
        self.save_object(id, ObjectContent::Axiom(draft), links, |connection, id| {
            AxiomRepository::new(connection).get(id)
        })
    }

    fn save_object<T>(
        &self,
        id: Option<&str>,
        content: ObjectContent,
        links: &[FieldLink],
        load: impl FnOnce(&Connection, &str) -> rusqlite::Result<Option<T>>,
    ) -> Result<T, String> {
        let snapshot = ObjectSnapshot {
            content,
            links: links.to_vec(),
        };
        self.write(|connection| {
            let saved = write_object(connection, id, snapshot, VersionSource::Edit)?;
            load(connection, &saved.entity_id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
        })
    }

    pub fn versions(&self, entity: &EntityRef) -> Result<Vec<ObjectVersion>, String> {
        self.read(|connection| list_versions(connection, entity))
    }

    /// 恢复会生成一个新版本，不删除之后的历史。
    pub fn restore_version(&self, version_id: &str) -> Result<EntityRef, String> {
        self.write(|connection| restore_version(connection, version_id))
    }

    /// 把字段里已有的文字改为引用，来自审计的建议。
    pub fn link_fields(&self, project_id: &str, links: &[ObjectRef]) -> Result<(), String> {
        self.write(|connection| {
            links
                .iter()
                .try_for_each(|link| link_field(connection, project_id, link))
        })
    }

    pub fn save_relation(
        &self,
        id: Option<&str>,
        mut draft: RelationDraft,
    ) -> Result<Relation, String> {
        draft.relation_type = required(&draft.relation_type, "请填写关系类型")?;
        if draft.source == draft.target {
            return Err("不能与自身建立关系".into());
        }
        self.write(|connection| {
            let relations = RelationRepository::new(connection);
            match id {
                Some(id) => relations.update(id, draft),
                None => relations.create(draft),
            }
        })
    }

    pub fn delete_relation(&self, id: &str) -> Result<(), String> {
        self.write(|connection| RelationRepository::new(connection).soft_delete(id))
    }

    pub fn restore_relation(&self, id: &str) -> Result<(), String> {
        self.write(|connection| RelationRepository::new(connection).restore(id))
    }

    pub fn delete_object(&self, entity: &EntityRef) -> Result<(), String> {
        self.write(|connection| delete_object(connection, entity))
    }

    pub fn restore_object(&self, entity: &EntityRef) -> Result<(), String> {
        self.write(|connection| restore_object(connection, entity))
    }

    /// 有意保留一个检查问题；涉及的内容之后有修改时自动失效。
    pub fn keep_issue(&self, project_id: &str, mut waiver: CheckWaiver) -> Result<(), String> {
        waiver.reason = required(&waiver.reason, "请写下保留的原因")?;
        self.write(|connection| CheckWaiverRepository::new(connection).save(project_id, &waiver))
    }

    pub fn unkeep_issue(&self, project_id: &str, issue_key: &str) -> Result<(), String> {
        self.write(|connection| {
            CheckWaiverRepository::new(connection).remove(project_id, issue_key)
        })
    }

    /// 要么全部改完，要么都不改。
    pub fn change_objects(
        &self,
        entities: &[EntityRef],
        change: BatchChange,
    ) -> Result<BatchUndo, String> {
        let change = match change {
            BatchChange::AddTag(tag) => BatchChange::AddTag(required(&tag, "请填写标签")?),
            BatchChange::SetEntryType(entry_type) => {
                BatchChange::SetEntryType(required(&entry_type, "请填写类型")?)
            }
            other => other,
        };
        self.write(|connection| change_objects(connection, entities, &change))
    }

    pub fn undo_change(&self, undo: &BatchUndo) -> Result<(), String> {
        self.write(|connection| undo_change(connection, undo))
    }

    pub fn deleted_objects(&self, project_id: &str) -> Result<Vec<DeletedObject>, String> {
        self.read(|connection| list_deleted(connection, project_id))
    }

    pub fn relation_suggestions(
        &self,
        project_id: &str,
        entity: &EntityRef,
    ) -> Result<Vec<RelationSuggestion>, String> {
        self.read(|connection| relation_suggestions(connection, project_id, entity.clone()))
    }

    // ---- 时间 ----

    /// 新增或修改一条变化；换了事件时从原来的事件里移走。
    pub fn save_change(&self, mut change: StateChange) -> Result<(), String> {
        let asked = match change.kind {
            ChangeKind::Place => "请填写去了哪里",
            ChangeKind::Condition => "请填写变成了什么状况",
            ChangeKind::Learned => "请填写得知了什么",
            ChangeKind::Gained => "请填写得到了什么",
            ChangeKind::Lost => "请填写失去了什么",
            ChangeKind::Role | ChangeKind::Trait => "",
        };
        if change.kind == ChangeKind::Trait {
            change.key = required(&change.key, "请填写特质名称")?;
        }
        if change.kind == ChangeKind::Role && change.value.trim().is_empty() {
            change.key = required(&change.key, "请填写身份")?;
        }
        if !asked.is_empty() {
            change.value = required(&change.value, asked)?;
        }
        self.write(|connection| save_change(connection, change))
    }

    /// 返回这次修改，可以用 [`Studio::undo_edit`] 撤销。
    pub fn delete_change(&self, id: &str) -> Result<Option<ObjectEdit>, String> {
        self.write(|connection| remove_change(connection, id))
    }

    pub fn undo_edit(&self, edit: &ObjectEdit) -> Result<(), String> {
        self.write(|connection| revert_edit(connection, edit))
    }

    pub fn arrange_event(&self, event_id: &str, slot: &Slot) -> Result<(), String> {
        self.write(|connection| arrange_event(connection, event_id, slot))
    }

    // ---- 语义检索 ----

    pub fn index_status(&self, project_id: &str) -> Result<RagIndexStatus, String> {
        let model = self.gateway.embedding_model()?;
        self.read(|connection| embedding_index_status(connection, project_id, model.as_deref()))
    }

    /// 没有配置嵌入模型或还没有索引时返回空列表，调用方只展示关键词结果。
    pub fn semantic_search(
        &self,
        project_id: &str,
        query: &str,
    ) -> Result<Vec<SearchResult>, String> {
        let matches = self.semantic_matches(project_id, query)?;
        self.read(|connection| semantic_search_results(connection, matches, SEMANTIC_LIMIT))
    }

    fn semantic_matches(&self, project_id: &str, query: &str) -> Result<Vec<VectorMatch>, String> {
        let Some(model) = self.gateway.embedding_model()? else {
            return Ok(Vec::new());
        };
        let candidates = self
            .read(|connection| load_vector_candidates_for_model(connection, project_id, &model))?;
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        let query_vector = self
            .gateway
            .embed(vec![query.to_string()])?
            .vectors
            .pop()
            .ok_or("嵌入模型没有返回向量")?;
        let mut matches = rank_vector_candidates(candidates, query_vector, SEMANTIC_LIMIT * 4);
        matches.retain(|item| item.score >= SEMANTIC_MIN_SCORE);
        Ok(matches)
    }

    // ---- 任务 ----

    pub fn jobs(&self, project_id: &str) -> Result<Vec<AiJob>, String> {
        self.read(|connection| {
            Ok(jobs::list_jobs(connection)?
                .into_iter()
                .filter(|job| job.project_id.as_deref() == Some(project_id))
                .collect())
        })
    }

    pub fn job_logs(&self, job_id: &str) -> Result<Vec<AiJobLog>, String> {
        self.read(|connection| jobs::list_job_logs(connection, job_id))
    }

    /// 只创建排队记录；随后在工作线程调用 [`Studio::run_job`]。
    pub fn submit_job(
        &self,
        project_id: &str,
        provider: AiProviderKind,
        input: JobInput,
    ) -> Result<AiJob, String> {
        let summary = input.summary();
        if summary.is_empty() {
            return Err(match input {
                JobInput::Simulation { .. } => "请描述要推演的情景",
                _ => "请输入问题",
            }
            .into());
        }
        let input_json = serde_json::to_string(&input).map_err(|error| error.to_string())?;
        self.write(|connection| {
            jobs::create_queued_job(
                connection,
                AiJobDraft {
                    project_id: Some(project_id.into()),
                    provider_kind: provider.slug().into(),
                    job_type: input.job_type().into(),
                    input_summary: summary,
                    input_json,
                },
            )
        })
    }

    pub fn retry_job(&self, job_id: &str) -> Result<AiJob, String> {
        self.write(|connection| jobs::retry_job(connection, job_id))
    }

    pub fn cancel_job(&self, job_id: &str) -> Result<AiJob, String> {
        self.cancelled_jobs().insert(job_id.into());
        self.write(|connection| jobs::cancel_job(connection, job_id))
            .map_err(|_| {
                self.cancelled_jobs().remove(job_id);
                "任务已经结束，无需取消".to_string()
            })
    }

    /// 阻塞直到任务结束，返回最终状态。前面有任务在跑时先排队等待。
    pub fn run_job(&self, job_id: &str) -> Result<AiJob, String> {
        let _turn = self
            .executor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.is_cancelled(job_id) {
            return self.finish_cancelled(job_id);
        }
        let job = self.write(|connection| jobs::mark_job_running(connection, job_id))?;
        let outcome = self.execute(&job);
        if self.is_cancelled(job_id) {
            return self.finish_cancelled(job_id);
        }
        self.write(|connection| match outcome {
            Ok(output) => jobs::complete_job_success(connection, job_id, output),
            Err(error) => jobs::fail_job(connection, job_id, error),
        })
    }

    fn finish_cancelled(&self, job_id: &str) -> Result<AiJob, String> {
        self.cancelled_jobs().remove(job_id);
        self.read(|connection| jobs::require_job(connection, job_id))
    }

    fn execute(&self, job: &AiJob) -> Result<String, String> {
        let project_id = job.project_id.as_deref().ok_or("任务没有关联项目")?;
        let provider = AiProviderKind::from_slug(&job.provider_kind)
            .ok_or_else(|| format!("未知的 AI 接口：{}", job.provider_kind))?;
        let messages = match job.input()? {
            JobInput::EmbeddingIndex => return self.rebuild_index(project_id, &job.id),
            JobInput::ImportExtract { proposals, .. } => {
                return self.extract_proposals(&job.id, provider, &proposals)
            }
            JobInput::ChapterCheck { chapter, .. } => {
                return self.check_chapter(project_id, &job.id, provider, &chapter)
            }
            JobInput::AgentChat {
                question,
                template_id,
                target,
                as_of,
            } => {
                let context = self.job_context(
                    project_id,
                    &job.id,
                    &question,
                    target.as_ref(),
                    as_of.as_deref(),
                    false,
                )?;
                let target_title = target.as_ref().and_then(|target| {
                    context
                        .references
                        .iter()
                        .find(|reference| {
                            reference.entity_type == target.entity_type
                                && reference.entity_id == target.entity_id
                        })
                        .map(|reference| reference.title.clone())
                });
                self.write(|connection| {
                    build_assistant_messages(
                        connection,
                        &question,
                        template_id.as_deref(),
                        target_title.as_deref(),
                        &context,
                    )
                })?
            }
            JobInput::Simulation {
                scenario,
                constraints,
            } => {
                let query = format!("{scenario}\n{constraints}");
                let context = self.job_context(project_id, &job.id, &query, None, None, true)?;
                self.write(|connection| {
                    build_simulation_messages(connection, &scenario, &constraints, &context)
                })?
            }
        };
        self.gateway
            .chat(provider, messages, &|| self.is_cancelled(&job.id))
    }

    fn job_context(
        &self,
        project_id: &str,
        job_id: &str,
        text: &str,
        target: Option<&EntityRef>,
        as_of: Option<&str>,
        include_axioms: bool,
    ) -> Result<ProjectContext, String> {
        let semantic = match self.semantic_matches(project_id, text) {
            Ok(matches) => matches,
            Err(error) => {
                self.log_job(
                    job_id,
                    "warn",
                    &format!("语义检索不可用，仅使用关键词：{error}"),
                )?;
                Vec::new()
            }
        };
        self.write(|connection| {
            let context = build_project_context(
                connection,
                project_id,
                ContextQuery {
                    text,
                    target,
                    as_of,
                    include_axioms,
                    semantic,
                },
            )?;
            jobs::save_job_references(connection, job_id, &context.references)?;
            jobs::append_job_log(
                connection,
                job_id,
                "info",
                &format!("引用 {} 条项目资料", context.references.len()),
            )?;
            Ok(context)
        })
    }

    fn rebuild_index(&self, project_id: &str, job_id: &str) -> Result<String, String> {
        let model = self
            .gateway
            .embedding_model()?
            .ok_or("请先启用 OpenAI 兼容接口并填写嵌入模型")?;
        let pending = self.write(|connection| {
            index_project_chunks(connection, project_id, CHUNK_CHARS)?;
            chunks_requiring_embedding(connection, project_id, &model)
        })?;
        for (batch_index, batch) in pending.chunks(EMBEDDING_BATCH).enumerate() {
            if self.is_cancelled(job_id) {
                return Ok(String::new());
            }
            let embeddings = self
                .gateway
                .embed(batch.iter().map(|chunk| chunk.text.clone()).collect())?;
            self.write(|connection| {
                for (chunk, vector) in batch.iter().zip(embeddings.vectors) {
                    upsert_embedding(connection, &chunk.id, &embeddings.model, vector)?;
                }
                Ok(())
            })?;
            let done = (batch_index * EMBEDDING_BATCH + batch.len()).min(pending.len());
            self.log_job(
                job_id,
                "info",
                &format!("已生成 {done}/{} 个切片向量", pending.len()),
            )?;
        }
        Ok(format!("索引已更新，新生成 {} 个切片向量", pending.len()))
    }

    /// 一批失败时保留其他批次的结果；全部失败才算任务失败。
    fn extract_proposals(
        &self,
        job_id: &str,
        provider: AiProviderKind,
        ids: &[String],
    ) -> Result<String, String> {
        let proposals = self.read(|connection| {
            let repository = ProposalRepository::new(connection);
            ids.iter()
                .filter_map(|id| repository.get(id).transpose())
                .collect::<rusqlite::Result<Vec<_>>>()
        })?;
        let batches = extraction_batches(proposals);
        let total: usize = batches.iter().map(|batch| batch.len()).sum();
        let (mut done, mut failed, mut reason) = (0, 0, None);
        for batch in &batches {
            let answer = self
                .gateway
                .chat(provider, batch.messages(), &|| self.is_cancelled(job_id));
            if self.is_cancelled(job_id) {
                return Ok(String::new());
            }
            match answer.and_then(|answer| batch.read(&answer)) {
                Ok(recognized) => {
                    done += recognized.len();
                    self.write(|connection| {
                        for (id, found) in recognized {
                            revise(connection, &id, |content| {
                                // 识别期间作者可能已经改过这一条。
                                if !content.edited {
                                    *content = found;
                                }
                            })?;
                        }
                        Ok(())
                    })?;
                }
                Err(error) => {
                    failed += batch.len();
                    self.log_job(
                        job_id,
                        "warn",
                        &format!("有 {} 条没有识别：{error}", batch.len()),
                    )?;
                    reason = Some(error);
                }
            }
        }
        match reason {
            Some(error) if failed == total => Err(error),
            _ if total == 0 => Ok("没有需要识别的内容".into()),
            _ if done < total => Ok(format!("识别了 {done} 条，{} 条保持原样", total - done)),
            _ => Ok(format!("识别了 {done} 条")),
        }
    }

    /// 一段失败时保留其他段的结果，并记下哪里没有检查；全部失败才算任务失败。
    fn check_chapter(
        &self,
        project_id: &str,
        job_id: &str,
        provider: AiProviderKind,
        chapter_id: &str,
    ) -> Result<String, String> {
        let chapter = self
            .read(|connection| ChapterRepository::new(connection).get(chapter_id))?
            .ok_or("这一章已被删除")?;
        let (mut answers, mut dropped, mut reason) = (Vec::new(), 0, None);
        let mut by_meaning = true;
        for text in chapter_segments(&chapter) {
            let semantic = if by_meaning {
                self.semantic_matches(project_id, &text)
            } else {
                Ok(Vec::new())
            };
            let semantic = match semantic {
                Ok(matches) => matches,
                Err(error) => {
                    by_meaning = false;
                    self.log_job(
                        job_id,
                        "warn",
                        &format!("语义检索不可用，仅按名称找资料：{error}"),
                    )?;
                    Vec::new()
                }
            };
            let segment = self.read(|connection| {
                let library = load_project_snapshot(connection, project_id)?;
                let materials = Materials::new(connection, project_id, &library)?;
                Ok(SegmentCheck::new(&materials, &chapter, text, &semantic))
            })?;
            let answer = self
                .gateway
                .chat(provider, segment.messages(), &|| self.is_cancelled(job_id));
            if self.is_cancelled(job_id) {
                return Ok(String::new());
            }
            let answer = match answer.and_then(|answer| segment.read(&answer)) {
                Ok(answer) => {
                    dropped += answer.dropped;
                    Some(answer)
                }
                Err(error) => {
                    self.log_job(job_id, "warn", &format!("有一段没有检查：{error}"))?;
                    reason = Some(error);
                    None
                }
            };
            answers.push((segment, answer));
        }
        let missed = answers
            .iter()
            .filter(|(_, answer)| answer.is_none())
            .count();
        if let Some(error) = reason.filter(|_| missed == answers.len()) {
            return Err(error);
        }
        if dropped > 0 {
            self.log_job(
                job_id,
                "info",
                &format!("丢弃 {dropped} 条在正文或资料里找不到原文的结果"),
            )?;
        }
        let outcome = CheckOutcome { answers };
        let found = self.write(|connection| {
            jobs::save_job_references(connection, job_id, &outcome.references())?;
            outcome.store(connection, &chapter)
        })?;
        let mut parts = vec![match found.conflicts {
            0 => "没有发现矛盾".to_string(),
            count => format!("发现 {count} 处矛盾"),
        }];
        if found.settings > 0 {
            parts.push(format!("{} 条新设定等待确认", found.settings));
        }
        if missed > 0 {
            parts.push(format!("有 {missed} 段没有检查"));
        }
        Ok(parts.join("，"))
    }

    fn log_job(&self, job_id: &str, level: &str, message: &str) -> Result<(), String> {
        self.write(|connection| jobs::append_job_log(connection, job_id, level, message))
            .map(drop)
    }

    fn cancelled_jobs(&self) -> MutexGuard<'_, HashSet<String>> {
        self.cancelled_jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn is_cancelled(&self, job_id: &str) -> bool {
        self.cancelled_jobs().contains(job_id)
    }

    // ---- 导入与待确认 ----

    /// 把旧设定拆成待确认的内容，一个来源一组。任何一个文件读不了就都不导入。
    /// 还没有项目时，读到内容后以来源的名称新建一个。
    pub fn import_settings(
        &self,
        project_id: Option<&str>,
        source: ImportSource,
    ) -> Result<ImportReport, String> {
        let documents = read_source(source)?;
        let sources: Vec<_> = documents
            .into_iter()
            .map(|(source, blocks)| {
                let contents = split(&source, blocks);
                (source, contents)
            })
            .filter(|(_, contents)| !contents.is_empty())
            .collect();
        let Some((first, _)) = sources.first() else {
            return Err("没有找到可以导入的文字".into());
        };
        let project = ProjectDraft {
            name: first.clone(),
            description: String::new(),
        };
        let report = self.write(|connection| {
            let project_id = match project_id {
                Some(id) => id.to_string(),
                None => ProjectRepository::new(connection).create(project)?.id,
            };
            propose(connection, &project_id, sources)
        })?;
        if report.added == 0 {
            return Err("这些内容已经在待确认里".into());
        }
        Ok(report)
    }

    pub fn proposals(&self, project_id: &str) -> Result<Vec<Proposal>, String> {
        self.read(|connection| ProposalRepository::new(connection).list_pending(project_id))
    }

    pub fn rename_proposal(&self, id: &str, name: &str) -> Result<(), String> {
        required(name, "请填写名称")?;
        self.write(|connection| {
            revise(connection, id, |content| {
                content.name = name.trim().into();
                content.edited = true;
            })
        })
    }

    pub fn classify_proposal(
        &self,
        id: &str,
        entity_type: &str,
        entry_type: &str,
    ) -> Result<(), String> {
        self.write(|connection| {
            revise(connection, id, |content| {
                content.entity_type = entity_type.into();
                content.entry_type = entry_type.into();
                content.edited = true;
            })
        })
    }

    /// 明确选了补充到哪里或单独新建，就视为要加入。
    pub fn merge_proposal(&self, id: &str, target: Option<EntityRef>) -> Result<(), String> {
        self.change_proposals(&[id.into()], |proposal| {
            proposal.content.merge = target.clone();
            proposal.content.selected = true;
            proposal.content.edited = true;
        })
    }

    pub fn select_proposals(&self, ids: &[String], selected: bool) -> Result<(), String> {
        self.change_proposals(ids, |proposal| proposal.content.selected = selected)
    }

    fn change_proposals(
        &self,
        ids: &[String],
        change: impl Fn(&mut Proposal),
    ) -> Result<(), String> {
        self.write(|connection| {
            let repository = ProposalRepository::new(connection);
            for id in ids {
                if let Some(mut proposal) = repository.get(id)? {
                    change(&mut proposal);
                    repository.save_content(id, &proposal.content)?;
                }
            }
            Ok(())
        })
    }

    /// 在一个事务里全部加入资料，返回撤销所需的信息。
    pub fn accept_proposals(&self, ids: &[String]) -> Result<AcceptUndo, String> {
        self.write(|connection| accept(connection, ids))
    }

    pub fn undo_accept(&self, undo: &AcceptUndo) -> Result<(), String> {
        self.write(|connection| undo_accept(connection, undo))
    }

    /// 记下一条内容：`merge` 指明已有对象时接在它后面，否则新建。
    pub fn write_note(
        &self,
        project_id: &str,
        content: ProposalContent,
    ) -> Result<AcceptUndo, String> {
        if content.name.trim().is_empty() {
            return Err("第一行写名称".into());
        }
        self.write(|connection| jot(connection, project_id, content))
    }

    pub fn dismiss_proposals(&self, ids: &[String]) -> Result<(), String> {
        self.write(|connection| {
            ProposalRepository::new(connection).set_status(ids, ProposalStatus::Dismissed)
        })
    }

    pub fn restore_proposals(&self, ids: &[String]) -> Result<(), String> {
        self.write(|connection| {
            ProposalRepository::new(connection).set_status(ids, ProposalStatus::Pending)
        })
    }

    // ---- 章节 ----

    pub fn chapters(&self, project_id: &str) -> Result<Vec<ChapterReview>, String> {
        self.read(|connection| review_chapters(connection, project_id))
    }

    /// 加在最后，发生的时间默认沿用上一章。返回新章节的编号。
    pub fn add_chapters(
        &self,
        project_id: &str,
        source: ImportSource,
    ) -> Result<Vec<String>, String> {
        let pasted = matches!(source, ImportSource::Text(_));
        let chapters: Vec<_> = read_source(source)?
            .into_iter()
            .flat_map(|(source, blocks)| {
                let name = if pasted { "" } else { source.as_str() };
                split_chapters(name, &blocks)
            })
            .collect();
        if chapters.is_empty() {
            return Err("没有找到正文".into());
        }
        self.write(|connection| {
            let repository = ChapterRepository::new(connection);
            let existing = repository.list_project(project_id)?;
            let event = existing.last().and_then(|last| last.event_id.clone());
            chapters
                .iter()
                .enumerate()
                .map(|(index, (title, body))| {
                    let title = match title.as_str() {
                        "" => format!("第 {} 章", existing.len() + index + 1),
                        title => title.into(),
                    };
                    repository.create(project_id, &title, body, event.as_deref())
                })
                .collect()
        })
    }

    /// 换上改过的正文，返回原来的正文供撤销。
    pub fn replace_chapter(&self, id: &str, source: ImportSource) -> Result<String, String> {
        let blocks: Vec<_> = read_source(source)?
            .into_iter()
            .flat_map(|(_, blocks)| blocks)
            .collect();
        self.set_chapter_body(id, required(&chapter_body(&blocks), "没有找到正文")?)
    }

    pub fn set_chapter_body(&self, id: &str, body: String) -> Result<String, String> {
        self.change_chapter(id, |chapter| std::mem::replace(&mut chapter.body, body))
    }

    pub fn rename_chapter(&self, id: &str, title: &str) -> Result<(), String> {
        let title = required(title, "请填写章节名称")?;
        self.change_chapter(id, |chapter| chapter.title = title)
    }

    pub fn place_chapter(&self, id: &str, event_id: Option<String>) -> Result<(), String> {
        self.change_chapter(id, |chapter| chapter.event_id = event_id)
    }

    fn change_chapter<T>(
        &self,
        id: &str,
        change: impl FnOnce(&mut Chapter) -> T,
    ) -> Result<T, String> {
        self.write(|connection| {
            let repository = ChapterRepository::new(connection);
            let mut chapter = repository
                .get(id)?
                .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
            let result = change(&mut chapter);
            repository.save(&chapter)?;
            Ok(result)
        })
    }

    pub fn arrange_chapter(&self, id: &str, before: Option<&str>) -> Result<(), String> {
        self.write(|connection| arrange_chapter(connection, id, before))
    }

    pub fn delete_chapter(&self, id: &str) -> Result<(), String> {
        self.write(|connection| ChapterRepository::new(connection).set_deleted(id, true))
    }

    pub fn restore_chapter(&self, id: &str) -> Result<(), String> {
        self.write(|connection| ChapterRepository::new(connection).set_deleted(id, false))
    }

    /// 检查这一章会发送多少内容；启用语义搜索时还可能多带几条资料。
    pub fn chapter_scope(&self, id: &str) -> Result<CheckScope, String> {
        self.read(|connection| {
            let chapter = ChapterRepository::new(connection)
                .get(id)?
                .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
            let library = load_project_snapshot(connection, &chapter.project_id)?;
            let materials = Materials::new(connection, &chapter.project_id, &library)?;
            Ok(check_scope(&materials, &chapter))
        })
    }

    pub fn searches_by_meaning(&self) -> bool {
        matches!(self.gateway.embedding_model(), Ok(Some(_)))
    }

    /// 都保留时要写原因。
    pub fn settle_finding(
        &self,
        id: &str,
        resolution: Resolution,
        reason: &str,
    ) -> Result<(), String> {
        let reason = if resolution == Resolution::Kept {
            required(reason, "请写下保留的原因")?
        } else {
            String::new()
        };
        self.write(|connection| ChapterRepository::new(connection).settle(id, resolution, &reason))
    }

    // ---- 提示词模板 ----

    pub fn prompt_templates(&self) -> Result<Vec<PromptTemplate>, String> {
        self.write(list_prompt_templates)
    }

    pub fn copy_prompt_template(&self, id: &str) -> Result<PromptTemplate, String> {
        self.write(|connection| copy_prompt_template(connection, id))
    }

    pub fn save_prompt_template(
        &self,
        draft: PromptTemplateDraft,
    ) -> Result<PromptTemplate, String> {
        required(&draft.name, "请填写模板名称")?;
        required(&draft.template, "请填写模板内容")?;
        self.write(|connection| save_prompt_template(connection, draft))
    }

    pub fn delete_prompt_template(&self, id: &str) -> Result<(), String> {
        self.write(|connection| delete_prompt_template(connection, id))
    }

    pub fn reset_prompt_templates(&self) -> Result<Vec<PromptTemplate>, String> {
        self.write(|connection| {
            reset_builtin_prompt_templates(connection)?;
            list_prompt_templates(connection)
        })
    }

    // ---- 归档 ----

    pub fn export_project(&self, project_id: &str, path: &Path) -> Result<(), String> {
        let archive = self.read(|connection| export_project(connection, project_id))?;
        let json = serde_json::to_string_pretty(&archive).map_err(|error| error.to_string())?;
        fs::write(path, json).map_err(|error| format!("写入归档失败：{error}"))
    }

    pub fn import_project(&self, path: &Path) -> Result<Project, String> {
        let json = fs::read_to_string(path).map_err(|error| format!("读取归档失败：{error}"))?;
        let archive = ProjectArchive::parse(&json)?;
        self.write(|connection| import_project(connection, archive))
            .map(|imported| imported.project)
    }

    pub fn backups(&self) -> Result<Vec<Backup>, String> {
        list_backups(&self.data_dir).map_err(|error| format!("读取备份失败：{error}"))
    }

    /// 全部项目回到备份时的内容；现在的资料会另存一份。
    pub fn restore_backup(&self, name: &str) -> Result<(), String> {
        let _idle = self
            .executor
            .try_lock()
            .map_err(|_| "有任务正在运行，请等它结束后再恢复备份")?;
        self.state.restore_backup(&self.data_dir, name)?;
        self.state
            .with_transaction(jobs::fail_interrupted_jobs)
            .map(drop)
    }

    // ---- 设置 ----

    pub fn provider_settings(&self) -> Result<Vec<AiProviderSettingsView>, String> {
        load_provider_settings(&self.config_dir, &self.secrets)
    }

    pub fn save_provider_settings(
        &self,
        draft: AiProviderSettingsDraft,
    ) -> Result<Vec<AiProviderSettingsView>, String> {
        save_provider_settings(&self.config_dir, vec![draft], &self.secrets)
    }

    pub fn test_provider(&self, provider: AiProviderKind) -> Result<String, String> {
        test_provider(self.gateway.as_ref(), provider)
    }

    /// 偏好文件缺失或损坏都回到默认值，不阻止启动。
    pub fn preferences(&self) -> Preferences {
        fs::read_to_string(self.config_dir.join(PREFERENCES_FILE))
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn save_preferences(&self, preferences: &Preferences) -> Result<(), String> {
        fs::create_dir_all(&self.config_dir)
            .map_err(|error| format!("创建设置目录失败：{error}"))?;
        let json = serde_json::to_string_pretty(preferences).map_err(|error| error.to_string())?;
        fs::write(self.config_dir.join(PREFERENCES_FILE), json)
            .map_err(|error| format!("保存偏好失败：{error}"))
    }

    pub fn diagnostics(&self) -> Result<Diagnostics, String> {
        Ok(Diagnostics {
            data_dir: self.data_dir.to_string_lossy().into_owned(),
            schema_version: self.read(current_schema_version)?,
            database_bytes: fs::metadata(self.data_dir.join("ameya.db"))
                .map_or(0, |metadata| metadata.len()),
        })
    }

    fn read<T>(
        &self,
        action: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        self.state.with_database(action)
    }

    fn write<T>(
        &self,
        action: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        self.state.with_transaction(action)
    }
}

fn required(value: &str, message: &str) -> Result<String, String> {
    match value.trim() {
        "" => Err(message.into()),
        value => Ok(value.into()),
    }
}

/// 每个来源的名称和内容块。任何一个文件读不了就都不读。
fn read_source(source: ImportSource) -> Result<Vec<(String, Vec<Value>)>, String> {
    match source {
        ImportSource::Text(text) => Ok(vec![("粘贴的文字".to_string(), read_pasted(&text))]),
        ImportSource::Files(paths) => paths
            .iter()
            .map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let blocks = fs::read(path)
                    .map_err(|error| error.to_string())
                    .and_then(|bytes| read_document(path, &bytes))
                    .map_err(|error| format!("「{name}」没有导入：{error}"))?;
                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                Ok((stem.into_owned(), blocks))
            })
            .collect(),
    }
}
