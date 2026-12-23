//! 图谱：资料与关系的画布，选中的对象在右侧面板里展开。

use std::sync::Arc;

use ameya_core::{
    domain::{
        object_ref::{LinkField, MENTION_FIELD},
        relation::EntityRef,
    },
    services::library::LibraryProjectSnapshot,
};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            button, callout, chip, column, computed, each, empty_state, row, signal, switch, when,
            widget, ChipElExt, IntoView,
        },
        Activate, GraphCanvas, GraphCanvasEvent, Icons, LengthSpec, SemanticColorRole, SizeChanged,
        StatusTone,
    },
    theme::space,
    ButtonKind, GraphEdge, GraphEdgeMarker, GraphEdgeRouting, GraphEndpoint, GraphModel, GraphNode,
    GraphPoint, GraphPort, GraphPortKind, GraphPortSide, GraphSelection, GraphSize, GraphViewport,
};

use super::{action, captioned, centered, list_row, muted, quiet, title, Msg};
use crate::{
    graph_layout::layout,
    ui::{entity_key, objects, parse_entity, send, title_of, Kind, Ui},
};

/// 再多就无法辨认，超出时提示用户缩小范围。
const NODE_LIMIT: usize = 160;
const LEFT: &str = "left";
const RIGHT: &str = "right";
const NODE_WIDTH: f32 = 148.0;
const NODE_HEIGHT: f32 = 32.0;
const FIT_PADDING: f32 = 48.0;

#[derive(Clone, PartialEq, Default)]
struct Scene {
    nodes: Vec<(String, Kind, String)>,
    edges: Vec<Link>,
    hidden: usize,
}

#[derive(Clone, PartialEq)]
struct Link {
    id: String,
    source: usize,
    target: usize,
    directed: bool,
}

pub fn page(ui: Ui) -> impl IntoView {
    let scene = computed(move || scene(ui));
    let positions = computed(move || {
        scene.with(|scene| {
            let edges: Vec<_> = scene
                .edges
                .iter()
                .map(|edge| (edge.source, edge.target))
                .collect();
            layout(scene.nodes.len(), &edges)
        })
    });
    let model = computed(move || scene.with(|scene| model(ui, scene, &positions.get())));
    let empty = move || scene.with(|scene| scene.nodes.is_empty());
    let kinds: Vec<_> = Kind::ALL
        .into_iter()
        .map(|kind| {
            chip(kind.label())
                .selected(move || ui.graph_kinds.with(|kinds| kinds.contains(&kind)))
                .on(move |_: &Activate| {
                    ui.graph_kinds.update(|kinds| {
                        if let Some(index) = kinds.iter().position(|item| *item == kind) {
                            kinds.remove(index);
                        } else {
                            kinds.push(kind);
                        }
                    });
                    ui.graph_viewport.set(None);
                })
        })
        .collect();
    column()
        .css(css! { width: 100%; height: 100%; })
        .children((
            row()
                .css(css! { gap: theme(space-xs); align-items: center; width: 100%; flex-shrink: 0; padding: theme(space-md) theme(space-xxxl); })
                .children((
                    kinds,
                    column().css(css! { flex-grow: 1; }),
                    switch("显示提到")
                        .width(Some(LengthSpec::Px(148.0)))
                        .model(ui.graph_mentions),
                    switch("只看邻域")
                        .width(Some(LengthSpec::Px(148.0)))
                        .model(ui.graph_nearby)
                        .disabled(move || ui.graph_focus.with(Option::is_none)),
                    button("适应画布")
                        .kind(ButtonKind::Ghost)
                        .on(move |_: &Activate| {
                            ui.graph_moved.set(Default::default());
                            ui.graph_viewport.set(None);
                        }),
                )),
            when(
                move || scene.with(|scene| scene.hidden > 0),
                move || {
                    row()
                        .css(css! { padding: 0 theme(space-xxxl) theme(space-md) theme(space-xxxl); width: 100%; })
                        .children(callout(Icons::About, StatusTone::Info, move || {
                            format!(
                                "还有 {} 个对象未显示。选中一个对象并打开「只看邻域」，或减少类型。",
                                scene.with(|scene| scene.hidden)
                            )
                        }))
                },
            ),
            when(empty, || {
                centered(
                    empty_state("没有可以显示的对象")
                        .message(Some(Arc::from("新建资料并建立关系，或打开上方的类型。")))
                        .icon(tabler::AFFILIATE),
                )
            }),
            when(move || !empty(), move || canvas(ui, model)).grow(),
        ))
}

fn canvas(ui: Ui, model: nana_ui::runtime::view::Computed<GraphModel>) -> impl IntoView {
    let size = signal(GraphSize::new(0.0, 0.0));
    widget(
        GraphCanvas::new("relations", GraphModel::default())
            .label("关系图谱")
            .style(super::filled()),
    )
    .bind(move |canvas| {
        let model = model.get();
        let fitted = ui.graph_viewport.get().or_else(|| {
            let size = size.get();
            let bounds = model.bounds().filter(|_| size.width > 0.0)?;
            let fit = GraphViewport::fit(bounds, size, FIT_PADDING);
            // 对象很少时不放大超过原尺寸。
            Some(if fit.zoom > 1.0 {
                let center = GraphPoint::new(size.width * 0.5, size.height * 0.5);
                fit.zoom_at(center, 1.0 / fit.zoom)
            } else {
                fit
            })
        });
        canvas.set_model(model);
        canvas.set_viewport(fitted.unwrap_or_default());
        canvas.set_selection(
            ui.graph_focus
                .with(|focus| focus.as_ref().map(entity_key))
                .map(|key| GraphSelection::Node(key.into())),
        );
    })
    .on(move |event: &SizeChanged| {
        size.set(GraphSize::new(event.width, event.height));
    })
    .on(move |event: &GraphCanvasEvent| match event {
        GraphCanvasEvent::SelectionChanged(selection) => {
            let focus = match selection {
                Some(GraphSelection::Node(node)) => parse_entity(node.as_str()),
                _ => None,
            };
            if focus.is_none() {
                ui.graph_nearby.set(false);
            }
            ui.graph_focus.set(focus);
        }
        GraphCanvasEvent::NodePositionChanged { node, position } => {
            ui.graph_moved.update(|moved| {
                moved.insert(node.as_str().into(), (position.x, position.y));
            });
        }
        GraphCanvasEvent::ViewportChanged(viewport) => {
            ui.graph_viewport.set(Some(*viewport));
        }
        _ => {}
    })
}

/// 右侧面板里的对象详情。
pub fn node(ui: Ui, entity: EntityRef) -> impl IntoView {
    let name = ui
        .library
        .with(|library| title_of(library, &entity))
        .unwrap_or_default();
    let kind = Kind::of(&entity).map(Kind::label).unwrap_or_default();
    let links = computed({
        let entity = entity.clone();
        move || neighbours(ui, &entity)
    });
    (
        column()
            .css(css! { gap: theme(space-xl); width: 100%; padding: 0 theme(space-xl); })
            .children((
                column()
                    .css(css! { gap: theme(space-xxs); width: 100%; })
                    .children((title(name), muted(kind))),
                row().css(css! { gap: theme(space-sm); }).children((
                    action("打开", Msg::Open(entity.clone())),
                    quiet("问助手", Msg::AskAbout(entity)),
                )),
            )),
        captioned(
            move || format!("相连 {}", links.with(Vec::len)),
            (),
            each(
                links,
                |link| link.clone(),
                |(label, other, title)| {
                    list_row(title)
                        .detail(label)
                        .on_cx(send::<_, Activate>(Msg::ShowInGraph(other)))
                },
            )
            .gap(space::XXS),
        ),
    )
}

fn neighbours(ui: Ui, entity: &EntityRef) -> Vec<(String, EntityRef, String)> {
    ui.library.with(|library| {
        edges(library, ui.graph_mentions.get())
            .into_iter()
            .filter_map(|(_, label, source, target, _)| {
                let other = if source == *entity {
                    target
                } else if target == *entity {
                    source
                } else {
                    return None;
                };
                let title = title_of(library, &other)?;
                Some((label, other, title))
            })
            .collect()
    })
}

type Edge = (String, String, EntityRef, EntityRef, bool);

/// 显式关系、事件参与和字段引用统一成图谱的边；正文里提到的对象按需显示。
fn edges(library: &LibraryProjectSnapshot, mentions: bool) -> Vec<Edge> {
    let relations = library.relations.iter().map(|relation| {
        (
            relation.id.clone(),
            relation.relation_type.clone(),
            relation.source.clone(),
            relation.target.clone(),
            relation.directed,
        )
    });
    let participants = library.participants.iter().map(|item| {
        let who = EntityRef {
            entity_type: item.entity_type.clone(),
            entity_id: item.entity_id.clone(),
        };
        (
            item.id.clone(),
            "参与".to_string(),
            who,
            Kind::Event.entity(&item.event_id),
            true,
        )
    });
    let references = library
        .references
        .iter()
        .filter(move |item| mentions || item.field != MENTION_FIELD)
        .map(|item| {
            let label = LinkField::find(&item.source.entity_type, &item.field)
                .map_or("提到", |field| field.label);
            (
                format!(
                    "{}:{}:{}",
                    item.field, item.source.entity_id, item.target.entity_id
                ),
                label.to_string(),
                item.source.clone(),
                item.target.clone(),
                true,
            )
        });
    relations.chain(participants).chain(references).collect()
}

fn scene(ui: Ui) -> Scene {
    let kinds = ui.graph_kinds.get();
    let focus = ui.graph_focus.get().filter(|_| ui.graph_nearby.get());
    let mentions = ui.graph_mentions.get();
    ui.library.with(|library| {
        let edges = edges(library, mentions);
        let near = |entity: &EntityRef| match &focus {
            None => true,
            Some(focus) => {
                entity == focus
                    || edges.iter().any(|(_, _, source, target, _)| {
                        (source == focus && target == entity)
                            || (target == focus && source == entity)
                    })
            }
        };
        let mut rows: Vec<_> = objects(library)
            .into_iter()
            .filter(|row| {
                (kinds.contains(&row.kind) || focus.as_ref() == Some(&row.entity))
                    && near(&row.entity)
            })
            .collect();
        // 关联多的对象优先进入画布，保证截断后仍是主干结构。
        rows.sort_by_key(|row| std::cmp::Reverse(row.links));
        let hidden = rows.len().saturating_sub(NODE_LIMIT);
        rows.truncate(NODE_LIMIT);
        let index = |entity: &EntityRef| rows.iter().position(|row| row.entity == *entity);
        let links = edges
            .iter()
            .filter_map(|(id, _, source, target, directed)| {
                Some(Link {
                    id: id.clone(),
                    source: index(source)?,
                    target: index(target)?,
                    directed: *directed,
                })
            })
            .collect();
        Scene {
            nodes: rows
                .iter()
                .map(|row| (entity_key(&row.entity), row.kind, row.title.clone()))
                .collect(),
            edges: links,
            hidden,
        }
    })
}

fn model(ui: Ui, scene: &Scene, positions: &[(f32, f32)]) -> GraphModel {
    ui.graph_moved.with(|moved| {
        let nodes: Vec<_> = scene
            .nodes
            .iter()
            .zip(positions)
            .map(|((key, kind, title), automatic)| {
                let (x, y) = moved.get(key).copied().unwrap_or(*automatic);
                GraphNode::new(
                    key.as_str(),
                    title.as_str(),
                    GraphPoint::new(x, y),
                    GraphSize::new(NODE_WIDTH, NODE_HEIGHT),
                )
                .with_port(GraphPort::new(
                    LEFT,
                    "",
                    GraphPortKind::Input,
                    GraphPortSide::Left,
                ))
                .with_port(GraphPort::new(
                    RIGHT,
                    "",
                    GraphPortKind::Output,
                    GraphPortSide::Right,
                ))
                .with_accent(accent(*kind))
                .fit_height_to_ports()
            })
            .collect();
        let edges: Vec<_> = scene
            .edges
            .iter()
            .map(|edge| {
                // 从面向对方的一侧连出，避免连线横穿节点标题。
                let (source, target) = (&nodes[edge.source], &nodes[edge.target]);
                let sides = if source.position.x <= target.position.x {
                    (RIGHT, LEFT)
                } else {
                    (LEFT, RIGHT)
                };
                let link = GraphEdge::new(
                    edge.id.as_str(),
                    GraphEndpoint::new(source.id.clone(), sides.0),
                    GraphEndpoint::new(target.id.clone(), sides.1),
                )
                .with_routing(GraphEdgeRouting::Straight);
                if edge.directed {
                    link.with_target_marker(GraphEdgeMarker::Arrow)
                } else {
                    link
                }
            })
            .collect();
        GraphModel::new(nodes, edges).unwrap_or_default()
    })
}

fn accent(kind: Kind) -> SemanticColorRole {
    match kind {
        Kind::Entry => SemanticColorRole::Muted,
        Kind::Character => SemanticColorRole::Accent,
        Kind::Event => SemanticColorRole::Success,
        Kind::Axiom => SemanticColorRole::Warning,
    }
}
