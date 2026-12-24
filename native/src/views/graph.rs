//! 图谱：资料与关系的画布，选中的对象在右侧面板里展开。

use std::{collections::HashSet, sync::Arc};

use ameya_core::{
    domain::{
        object_ref::{LinkField, MENTION_FIELD},
        relation::EntityRef,
    },
    services::{library::LibraryProjectSnapshot, timeline::Timeline},
};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            button, callout, chip, column, computed, each, empty_state, row, segmented,
            segmented_option, signal, switch, when, widget, ChipElExt, IntoView,
        },
        Activate, GraphCanvas, GraphCanvasEvent, IconButton, Icons, LengthSpec, SemanticColorRole,
        SizeChanged, StatusTone,
    },
    theme::space,
    ButtonKind, GraphEdge, GraphEdgeMarker, GraphEdgeRouting, GraphEndpoint, GraphModel, GraphNode,
    GraphPoint, GraphPort, GraphPortKind, GraphPortSide, GraphSelection, GraphSize, GraphViewport,
};

use super::{action, captioned, centered, list_row, muted, quiet, title, Msg};
use crate::{
    graph_layout::layout,
    ui::{entity_key, objects, parse_entity, send, title_of, Kind, Reach, Ui},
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
    label: String,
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
    column()
        .css(css! { width: 100%; height: 100%; })
        .children((
            row()
                .css(css! { gap: theme(space-xs); align-items: center; width: 100%; flex-shrink: 0; padding: theme(space-md) theme(space-xxxl); })
                .children((
                    muted(move || {
                        let center = center(ui).filter(|_| ui.graph_reach.get() != Reach::All);
                        center
                            .and_then(|center| ui.library.with(|library| title_of(library, &center)))
                            .map_or_else(String::new, |title| format!("以{title}为中心"))
                    }),
                    column().css(css! { flex-grow: 1; }),
                    super::as_of(ui),
                    button("适应画布")
                        .kind(ButtonKind::Ghost)
                        .on(move |_: &Activate| {
                            ui.graph_moved.set(Default::default());
                            ui.graph_viewport.set(None);
                        }),
                    widget(
                        IconButton::new(tabler::ADJUSTMENTS_HORIZONTAL, "显示选项")
                            .with_tooltip("显示选项"),
                    )
                    .on(move |_: &Activate| ui.graph_options.update(|open| *open = !*open)),
                )),
            when(ui.graph_options, move || options(ui)),
            when(
                move || scene.with(|scene| scene.hidden > 0),
                move || {
                    row()
                        .css(css! { padding: 0 theme(space-xxxl) theme(space-md) theme(space-xxxl); width: 100%; })
                        .children(callout(Icons::About, StatusTone::Info, move || {
                            format!(
                                "还有 {} 个对象未显示。在「显示选项」里少看几层，或减少类型。",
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

/// 显示几层、哪些类型，以及要不要正文里的提到。
fn options(ui: Ui) -> impl IntoView {
    let reach: Vec<_> = Reach::ALL
        .into_iter()
        .map(|reach| {
            segmented_option(reach.label())
                .selected(move || ui.graph_reach.get() == reach)
                .on_select(move || {
                    ui.graph_reach.set(reach);
                    ui.graph_viewport.set(None);
                })
        })
        .collect();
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
    row()
        .css(css! { gap: theme(space-xs); align-items: center; width: 100%; flex-shrink: 0; padding: 0 theme(space-xxxl) theme(space-md) theme(space-xxxl); })
        .children((
            segmented()
                .label(Some(Arc::from("显示几层")))
                .children(reach),
            column().css(css! { width: theme(space-xxxl); }),
            kinds,
            column().css(css! { flex-grow: 1; }),
            switch("显示提到")
                .width(Some(LengthSpec::Px(148.0)))
                .model(ui.graph_mentions),
        ))
}

/// 指定的中心，否则是最近打开的对象，再否则是关联最多的。
fn center(ui: Ui) -> Option<EntityRef> {
    ui.library.with(|library| {
        let exists = |entity: &EntityRef| title_of(library, entity).is_some();
        ui.graph_center.get().filter(&exists).or_else(|| {
            ui.recent
                .with(|recent| recent.iter().find(|entity| exists(entity)).cloned())
                .or_else(|| {
                    objects(library)
                        .into_iter()
                        .max_by_key(|row| row.links)
                        .map(|row| row.entity)
                })
        })
    })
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
                    button("以它为中心").kind(ButtonKind::Ghost).on({
                        let entity = entity.clone();
                        move |_: &Activate| {
                            ui.graph_center.set(Some(entity.clone()));
                            ui.graph_moved.set(Default::default());
                            ui.graph_viewport.set(None);
                        }
                    }),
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
    let as_of = ui.as_of();
    ui.library.with(|library| {
        edges(library, ui.graph_mentions.get(), as_of.as_deref())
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

/// 截至某个事件时还没发生的事件和不成立的规则。
fn absent(library: &LibraryProjectSnapshot, as_of: Option<&str>) -> HashSet<EntityRef> {
    if as_of.is_none() {
        return HashSet::new();
    }
    let timeline = Timeline::new(library);
    let events = library
        .events
        .iter()
        .filter(|event| !timeline.has_happened(&event.id, as_of))
        .map(|event| Kind::Event.entity(&event.id));
    let rules = library
        .axioms
        .iter()
        .filter(|rule| !timeline.holds(&rule.span, as_of))
        .map(|rule| Kind::Axiom.entity(&rule.id));
    events.chain(rules).collect()
}

/// 显式关系、事件参与和字段引用统一成图谱的边；正文里提到的对象按需显示。
/// 已经结束的关系只在看它成立的时候出现。
fn edges(library: &LibraryProjectSnapshot, mentions: bool, as_of: Option<&str>) -> Vec<Edge> {
    let timeline = Timeline::new(library);
    let relations = library
        .relations
        .iter()
        .filter(|relation| timeline.holds(&relation.span, as_of))
        .map(|relation| {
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
    let center = center(ui);
    let depth = match ui.graph_reach.get() {
        Reach::One => 1,
        Reach::Two => 2,
        Reach::All => 0,
    };
    let mentions = ui.graph_mentions.get();
    let as_of = ui.as_of();
    ui.library.with(|library| {
        let absent = absent(library, as_of.as_deref());
        let edges: Vec<_> = edges(library, mentions, as_of.as_deref())
            .into_iter()
            .filter(|(_, _, source, target, _)| {
                !absent.contains(source) && !absent.contains(target)
            })
            .collect();
        // 从中心一层一层向外走，不显示的类型不经过。
        let shown = |entity: &EntityRef| Kind::of(entity).is_some_and(|kind| kinds.contains(&kind));
        let mut near: HashSet<EntityRef> = center.iter().cloned().collect();
        for _ in 0..depth {
            let next: Vec<_> = edges
                .iter()
                .flat_map(|(_, _, source, target, _)| [(source, target), (target, source)])
                .filter(|(from, to)| near.contains(from) && shown(to))
                .map(|(_, to)| to.clone())
                .collect();
            near.extend(next);
        }
        let mut rows: Vec<_> = objects(library)
            .into_iter()
            .filter(|row| {
                !absent.contains(&row.entity)
                    && if depth == 0 {
                        kinds.contains(&row.kind)
                    } else {
                        near.contains(&row.entity)
                    }
            })
            .collect();
        // 关联多的对象优先进入画布，保证截断后仍是主干结构。
        rows.sort_by_key(|row| std::cmp::Reverse(row.links));
        let hidden = rows.len().saturating_sub(NODE_LIMIT);
        rows.truncate(NODE_LIMIT);
        let index = |entity: &EntityRef| rows.iter().position(|row| row.entity == *entity);
        // 两个对象之间只画一条线，几种关系写在一起。
        let mut links: Vec<Link> = Vec::new();
        for (id, label, source, target, directed) in &edges {
            let (Some(source), Some(target)) = (index(source), index(target)) else {
                continue;
            };
            let same = links.iter_mut().find(|link| {
                [(link.source, link.target), (link.target, link.source)].contains(&(source, target))
            });
            match same {
                Some(link) => {
                    if !link.label.split('、').any(|part| part == label) {
                        link.label = format!("{}、{label}", link.label);
                    }
                    link.directed &= *directed && link.source == source;
                }
                None => links.push(Link {
                    id: id.clone(),
                    label: label.clone(),
                    source,
                    target,
                    directed: *directed,
                }),
            }
        }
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

/// 只看一层时每条线都写出关系，更多时只写选中的对象的，避免拥挤。
fn model(ui: Ui, scene: &Scene, positions: &[(f32, f32)]) -> GraphModel {
    let every = ui.graph_reach.get() == Reach::One;
    let selected = ui.graph_focus.with(|focus| focus.as_ref().map(entity_key));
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
                let named = every
                    || [edge.source, edge.target]
                        .iter()
                        .any(|end| selected.as_ref() == Some(&scene.nodes[*end].0));
                let link = if named {
                    link.with_label(edge.label.as_str())
                } else {
                    link
                };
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
