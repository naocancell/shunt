//! 提交图谱矢量拓扑画布渲染模块（1:1 复刻 `GraphCanvas.tsx` 与迁移规格书 3.8.2）
//!
//! 设计要点：
//! - 严格对齐原前端几何常量：`ROW_HEIGHT = 30.0`、`LANE_WIDTH = 16.0`、`LANE_OFFSET = 14.0`、
//!   `NODE_RADIUS = 4.2`、`MERGE_NODE_RADIUS = 4.9`、`LINE_WIDTH = 1.8`。
//! - 针对 `uniform_list` 定高逐行渲染优化：在 `GraphLayout::build` 中一次性预计算每一行
//!   穿越的拓扑边片段，利用 de Casteljau 算法在 `t = 0.5`（行边界 `y = 30.0 / 0.0`）精确
//!   切分三次贝塞尔分支/合并曲线，杜绝跨行断线、浮点接缝或越界绘制。
//! - 所有节点圆与隔离描边使用 `paint_quad` 解析式圆角矩形（`corner_radii = r`）绘制，
//!   线条与虚线使用 `gpui::PathBuilder`（`LineCap::Round` / `LineJoin::Round`）绘制。

use std::collections::HashMap;

use gpui::{
    AnyElement, BorderStyle, Bounds, Corners, Edges, Hsla, IntoElement, PathBuilder, PathStyle,
    Pixels, Point, StrokeOptions, Styled, Window, canvas, fill, point, px, quad, size,
};
use shunt_core::CommitNode;

use crate::theme::GitPalette;

/// 提交图谱单行固定高度（px，与 `uniform_list` 和 `theme::GRAPH_ROW_HEIGHT` 严格一致）
pub const ROW_HEIGHT: f32 = 30.0;
/// 拓扑车道水平间距（px）
pub const LANE_WIDTH: f32 = 16.0;
/// 第 0 车道中心 X 偏移（px）
pub const LANE_OFFSET: f32 = 14.0;
/// 普通提交节点圆点半径（px）
pub const NODE_RADIUS: f32 = 4.2;
/// 合并提交节点外圆半径（px）
pub const MERGE_NODE_RADIUS: f32 = 4.9;
/// 拓扑连线线宽（px）
pub const LINE_WIDTH: f32 = 1.8;

/// 单行垂直中心 Y 坐标
#[inline]
pub fn row_center_y() -> f32 {
    ROW_HEIGHT * 0.5
}

/// 指定车道中心 X 坐标
#[inline]
pub fn lane_center_x(lane: usize) -> f32 {
    lane as f32 * LANE_WIDTH + LANE_OFFSET
}

/// 按车道索引周期读取主题色板中的 `lanes[0..8]`
#[inline]
pub fn lane_color(lane: usize, palette: &GitPalette) -> Hsla {
    palette.lanes[lane % palette.lanes.len()]
}

/// 计算提交列表所需的最大车道下标（兼顾连线起止车道避免右端裁切）
pub fn compute_max_lane(commits: &[CommitNode]) -> usize {
    let mut max_lane = 0usize;
    for commit in commits {
        max_lane = max_lane.max(commit.lane);
        for conn in &commit.connections {
            max_lane = max_lane.max(conn.from_lane).max(conn.to_lane);
        }
    }
    max_lane
}

/// 根据最大车道下标计算图谱列逻辑宽度（px）
#[inline]
pub fn graph_column_width(max_lane: usize) -> f32 {
    let visible_lanes = (max_lane + 1).max(2);
    visible_lanes as f32 * LANE_WIDTH + LANE_OFFSET + 10.0
}

/// 三次贝塞尔曲线 4 个控制点（行局部坐标系）
#[derive(Debug, Clone, Copy)]
struct CubicSeg {
    p0: (f32, f32),
    c1: (f32, f32),
    c2: (f32, f32),
    p3: (f32, f32),
}

/// 使用 de Casteljau 算法在 `t = 0.5` 处精确二等分三次贝塞尔曲线
///
/// 因 `drawLaneConnection` 的控制点对称分布在行交界两侧，
/// `t = 0.5` 处的分割点 Y 坐标严格等于相邻两行的交界线 `y = 30.0 / 0.0`。
fn split_cubic_half(p0: (f32, f32), c1: (f32, f32), c2: (f32, f32), p3: (f32, f32)) -> (CubicSeg, CubicSeg) {
    let mid = |a: (f32, f32), b: (f32, f32)| -> (f32, f32) {
        ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5)
    };
    let m01 = mid(p0, c1);
    let m12 = mid(c1, c2);
    let m23 = mid(c2, p3);
    let m012 = mid(m01, m12);
    let m123 = mid(m12, m23);
    let center = mid(m012, m123);

    (
        CubicSeg {
            p0,
            c1: m01,
            c2: m012,
            p3: center,
        },
        CubicSeg {
            p0: center,
            c1: m123,
            c2: m23,
            p3,
        },
    )
}

/// 单个提交行内需要绘制的局部矢量边片段
#[derive(Debug, Clone, Copy)]
enum EdgeShape {
    /// 垂直直线（同车道或分支过渡后的垂直段）
    Vertical { x: f32, y0: f32, y1: f32 },
    /// 单段三次贝塞尔曲线（局部坐标，已按行边界切分）
    Cubic(CubicSeg),
    /// 父提交不在已加载切片内的短渐隐延续线
    Dangling {
        from_x: f32,
        to_x: f32,
        from_y: f32,
        end_y: f32,
        curved: bool,
    },
}

/// 行级边片段元数据（记录着色车道及是否为主干直线以控制绘制层级）
#[derive(Debug, Clone, Copy)]
pub struct RowEdgeSegment {
    color_lane: usize,
    is_main_trunk: bool,
    shape: EdgeShape,
}

/// 预计算的提交图谱拓扑布局（随 `commits` 或 `head_commit_sha` 变化重建一次）
#[derive(Debug, Clone, Default)]
pub struct GraphLayout {
    /// 最大车道编号
    pub max_lane: usize,
    /// 图谱列推荐逻辑宽度（px）
    pub column_width: f32,
    /// HEAD 提交在 `commits` 中的下标
    pub head_index: Option<usize>,
    /// HEAD 节点所在车道（无 HEAD 时默认为 0）
    pub head_lane: usize,
    /// SHA -> `commits` 数组下标映射表
    pub sha_to_index: HashMap<String, usize>,
    /// 每一提交行需要绘制的边片段列表（下标与 `commits` 一一对应）
    row_segments: Vec<Vec<RowEdgeSegment>>,
}

impl GraphLayout {
    /// 基于当前提交切片构建逐行拓扑边布局
    pub fn build(commits: &[CommitNode], head_commit_sha: Option<&str>) -> Self {
        let len = commits.len();
        let mut sha_to_index = HashMap::with_capacity(len);
        for (idx, commit) in commits.iter().enumerate() {
            sha_to_index.insert(commit.sha.clone(), idx);
        }

        let max_lane = compute_max_lane(commits);
        let column_width = graph_column_width(max_lane);

        let head_index = head_commit_sha
            .and_then(|sha| sha_to_index.get(sha).copied())
            .or_else(|| commits.iter().position(|c| c.refs.iter().any(|r| r.is_head)));
        let head_lane = head_index
            .and_then(|idx| commits.get(idx))
            .map(|c| c.lane)
            .unwrap_or(0);

        let mut row_segments: Vec<Vec<RowEdgeSegment>> = vec![Vec::new(); len];
        let cy = row_center_y();

        for (from_row, commit) in commits.iter().enumerate() {
            for conn in &commit.connections {
                let from_lane = conn.from_lane;
                let to_lane = conn.to_lane;
                let from_x = lane_center_x(from_lane);
                let to_x = lane_center_x(to_lane);

                // 连线取色规则：向右分出取子轨道色 to_lane，其余（直下/汇回）取 from_lane
                let color_lane = if from_lane < to_lane {
                    to_lane
                } else {
                    from_lane
                };
                let is_main_trunk = from_lane == 0 && to_lane == 0;

                let Some(&parent_row) = sha_to_index.get(&conn.parent_sha) else {
                    // 父提交不在当前已加载切片内：仅在源节点行绘制渐隐延续线
                    let end_y = cy + ROW_HEIGHT * 0.92;
                    let curved = from_lane != to_lane && (from_x - to_x).abs() >= 0.5;
                    row_segments[from_row].push(RowEdgeSegment {
                        color_lane,
                        is_main_trunk: false,
                        shape: EdgeShape::Dangling {
                            from_x,
                            to_x: if curved { to_x } else { from_x },
                            from_y: cy,
                            end_y,
                            curved,
                        },
                    });
                    continue;
                };

                // 防御异常倒序连线（理论上 git 拓扑总是子行 < 父行）
                if parent_row < from_row {
                    continue;
                }

                // 场景 1：同车道或横坐标重合 -> 垂直直线
                if from_lane == to_lane || (from_x - to_x).abs() < 0.5 {
                    if parent_row == from_row {
                        continue;
                    }
                    // 略微外延 0.25px 消除非整数 DPI 缩放下的行间 1px 缝隙
                    row_segments[from_row].push(RowEdgeSegment {
                        color_lane,
                        is_main_trunk,
                        shape: EdgeShape::Vertical {
                            x: from_x,
                            y0: cy,
                            y1: ROW_HEIGHT + 0.25,
                        },
                    });
                    for row in (from_row + 1)..parent_row {
                        row_segments[row].push(RowEdgeSegment {
                            color_lane,
                            is_main_trunk,
                            shape: EdgeShape::Vertical {
                                x: from_x,
                                y0: -0.25,
                                y1: ROW_HEIGHT + 0.25,
                            },
                        });
                    }
                    row_segments[parent_row].push(RowEdgeSegment {
                        color_lane,
                        is_main_trunk,
                        shape: EdgeShape::Vertical {
                            x: from_x,
                            y0: -0.25,
                            y1: cy,
                        },
                    });
                    continue;
                }

                // 场景 2：同行横向连接（极少见防御分支）
                if parent_row == from_row {
                    let mid_x = (from_x + to_x) * 0.5;
                    row_segments[from_row].push(RowEdgeSegment {
                        color_lane,
                        is_main_trunk: false,
                        shape: EdgeShape::Cubic(CubicSeg {
                            p0: (from_x, cy),
                            c1: (mid_x, cy),
                            c2: (mid_x, cy),
                            p3: (to_x, cy),
                        }),
                    });
                    continue;
                }

                // 场景 3：向右分出（在前 1 行内平滑三次贝塞尔弯折，随后沿目标车道垂直直下）
                if from_lane < to_lane {
                    let cp = ROW_HEIGHT * 0.52;
                    let (top_half, bot_half_shifted) = split_cubic_half(
                        (from_x, cy),
                        (from_x, cy + cp),
                        (to_x, ROW_HEIGHT + cy - cp),
                        (to_x, ROW_HEIGHT + cy),
                    );
                    let bot_half = CubicSeg {
                        p0: (bot_half_shifted.p0.0, bot_half_shifted.p0.1 - ROW_HEIGHT),
                        c1: (bot_half_shifted.c1.0, bot_half_shifted.c1.1 - ROW_HEIGHT),
                        c2: (bot_half_shifted.c2.0, bot_half_shifted.c2.1 - ROW_HEIGHT),
                        p3: (bot_half_shifted.p3.0, bot_half_shifted.p3.1 - ROW_HEIGHT),
                    };

                    row_segments[from_row].push(RowEdgeSegment {
                        color_lane,
                        is_main_trunk: false,
                        shape: EdgeShape::Cubic(top_half),
                    });

                    let bend_end_row = from_row + 1;
                    row_segments[bend_end_row].push(RowEdgeSegment {
                        color_lane,
                        is_main_trunk: false,
                        shape: EdgeShape::Cubic(bot_half),
                    });

                    if parent_row > bend_end_row {
                        row_segments[bend_end_row].push(RowEdgeSegment {
                            color_lane,
                            is_main_trunk: false,
                            shape: EdgeShape::Vertical {
                                x: to_x,
                                y0: cy,
                                y1: ROW_HEIGHT + 0.25,
                            },
                        });
                        for row in (bend_end_row + 1)..parent_row {
                            row_segments[row].push(RowEdgeSegment {
                                color_lane,
                                is_main_trunk: false,
                                shape: EdgeShape::Vertical {
                                    x: to_x,
                                    y0: -0.25,
                                    y1: ROW_HEIGHT + 0.25,
                                },
                            });
                        }
                        row_segments[parent_row].push(RowEdgeSegment {
                            color_lane,
                            is_main_trunk: false,
                            shape: EdgeShape::Vertical {
                                x: to_x,
                                y0: -0.25,
                                y1: cy,
                            },
                        });
                    }
                    continue;
                }

                // 场景 4：从右侧汇回左侧主干（先沿右侧车道垂直直下，最后 1 行平滑三次贝塞尔汇入）
                let bend_start_row = parent_row - 1;
                let cp = ROW_HEIGHT * 0.52;
                let (top_half, bot_half_shifted) = split_cubic_half(
                    (from_x, cy),
                    (from_x, cy + cp),
                    (to_x, ROW_HEIGHT + cy - cp),
                    (to_x, ROW_HEIGHT + cy),
                );
                let bot_half = CubicSeg {
                    p0: (bot_half_shifted.p0.0, bot_half_shifted.p0.1 - ROW_HEIGHT),
                    c1: (bot_half_shifted.c1.0, bot_half_shifted.c1.1 - ROW_HEIGHT),
                    c2: (bot_half_shifted.c2.0, bot_half_shifted.c2.1 - ROW_HEIGHT),
                    p3: (bot_half_shifted.p3.0, bot_half_shifted.p3.1 - ROW_HEIGHT),
                };

                if bend_start_row > from_row {
                    row_segments[from_row].push(RowEdgeSegment {
                        color_lane,
                        is_main_trunk: false,
                        shape: EdgeShape::Vertical {
                            x: from_x,
                            y0: cy,
                            y1: ROW_HEIGHT + 0.25,
                        },
                    });
                    for row in (from_row + 1)..bend_start_row {
                        row_segments[row].push(RowEdgeSegment {
                            color_lane,
                            is_main_trunk: false,
                            shape: EdgeShape::Vertical {
                                x: from_x,
                                y0: -0.25,
                                y1: ROW_HEIGHT + 0.25,
                            },
                        });
                    }
                    row_segments[bend_start_row].push(RowEdgeSegment {
                        color_lane,
                        is_main_trunk: false,
                        shape: EdgeShape::Vertical {
                            x: from_x,
                            y0: -0.25,
                            y1: cy,
                        },
                    });
                }

                row_segments[bend_start_row].push(RowEdgeSegment {
                    color_lane,
                    is_main_trunk: false,
                    shape: EdgeShape::Cubic(top_half),
                });
                row_segments[parent_row].push(RowEdgeSegment {
                    color_lane,
                    is_main_trunk: false,
                    shape: EdgeShape::Cubic(bot_half),
                });
            }
        }

        Self {
            max_lane,
            column_width,
            head_index,
            head_lane,
            sha_to_index,
            row_segments,
        }
    }

    /// 读取指定提交行预计算的拓扑边片段
    pub fn segments_for_row(&self, commit_idx: usize) -> &[RowEdgeSegment] {
        self.row_segments
            .get(commit_idx)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

/// 生成带圆角端点和圆角拐角的描边 `PathBuilder`
fn stroke_builder(width: f32) -> PathBuilder {
    PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: gpui::LineCap::Round,
        line_join: gpui::LineJoin::Round,
        miter_limit: 4.0,
    }))
}

/// 绘制实心圆（基于 `paint_quad` 解析式圆角抗锯齿）
fn paint_filled_circle(
    window: &mut Window,
    center: Point<Pixels>,
    radius: f32,
    color: Hsla,
) {
    let diameter = radius * 2.0;
    let bounds = Bounds::new(
        point(center.x - px(radius), center.y - px(radius)),
        size(px(diameter), px(diameter)),
    );
    window.paint_quad(fill(bounds, color).corner_radii(px(radius)));
}

/// 绘制描边圆环（基于 `paint_quad`）
fn paint_ring_circle(
    window: &mut Window,
    center: Point<Pixels>,
    radius: f32,
    stroke_width: f32,
    color: Hsla,
) {
    let outer_r = radius + stroke_width * 0.5;
    let diameter = outer_r * 2.0;
    let bounds = Bounds::new(
        point(center.x - px(outer_r), center.y - px(outer_r)),
        size(px(diameter), px(diameter)),
    );
    let transparent = Hsla {
        h: 0.0,
        s: 0.0,
        l: 0.0,
        a: 0.0,
    };
    window.paint_quad(quad(
        bounds,
        Corners::all(px(outer_r)),
        transparent,
        Edges::all(px(stroke_width)),
        color,
        BorderStyle::Solid,
    ));
}

/// 将指定 alpha 应用到颜色副本上
#[inline]
fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla {
        a: (color.a * alpha).clamp(0.0, 1.0),
        ..color
    }
}

/// 计算三次贝塞尔曲线在参数 `t` 处的点
#[inline]
fn eval_cubic(p0: (f32, f32), c1: (f32, f32), c2: (f32, f32), p3: (f32, f32), t: f32) -> (f32, f32) {
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    let t2 = t * t;
    let w0 = mt2 * mt;
    let w1 = 3.0 * mt2 * t;
    let w2 = 3.0 * mt * t2;
    let w3 = t2 * t;
    (
        w0 * p0.0 + w1 * c1.0 + w2 * c2.0 + w3 * p3.0,
        w0 * p0.1 + w1 * c1.1 + w2 * c2.1 + w3 * p3.1,
    )
}

/// 绘制单条拓扑边片段
fn paint_edge_segment(
    window: &mut Window,
    origin: Point<Pixels>,
    seg: RowEdgeSegment,
    palette: &GitPalette,
) {
    let color = lane_color(seg.color_lane, palette);
    let pt = |x: f32, y: f32| point(origin.x + px(x), origin.y + px(y));

    match seg.shape {
        EdgeShape::Vertical { x, y0, y1 } => {
            let mut builder = stroke_builder(LINE_WIDTH);
            builder.move_to(pt(x, y0));
            builder.line_to(pt(x, y1));
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
        EdgeShape::Cubic(c) => {
            let mut builder = stroke_builder(LINE_WIDTH);
            builder.move_to(pt(c.p0.0, c.p0.1));
            builder.cubic_bezier_to(
                pt(c.p3.0, c.p3.1),
                pt(c.c1.0, c.c1.1),
                pt(c.c2.0, c.c2.1),
            );
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
        EdgeShape::Dangling {
            from_x,
            to_x,
            from_y,
            end_y,
            curved,
        } => {
            // GPUI PathBuilder 暂不支持线性渐变描边，采用 4 段透明度递减模拟平滑渐隐
            let dy = end_y - from_y;
            let cp = dy * 0.52;
            let alphas = [0.95_f32, 0.65, 0.38, 0.14];
            let steps = alphas.len();
            for (i, alpha) in alphas.iter().copied().enumerate() {
                let t0 = i as f32 / steps as f32;
                let t1 = (i + 1) as f32 / steps as f32;
                let (x0, y0, x1, y1) = if curved {
                    let a = eval_cubic(
                        (from_x, from_y),
                        (from_x, from_y + cp),
                        (to_x, end_y - cp),
                        (to_x, end_y),
                        t0,
                    );
                    let b = eval_cubic(
                        (from_x, from_y),
                        (from_x, from_y + cp),
                        (to_x, end_y - cp),
                        (to_x, end_y),
                        t1,
                    );
                    (a.0, a.1, b.0, b.1)
                } else {
                    (from_x, from_y + dy * t0, from_x, from_y + dy * t1)
                };
                let mut builder = stroke_builder(LINE_WIDTH);
                builder.move_to(pt(x0, y0));
                builder.line_to(pt(x1, y1));
                if let Ok(path) = builder.build() {
                    window.paint_path(path, with_alpha(color, alpha));
                }
            }
        }
    }
}

/// 渲染顶部「未提交变更」虚拟行左侧的空心虚线圆环与向下虚线轨道
pub fn render_uncommitted_graph_cell(layout: &GraphLayout, palette: &GitPalette) -> AnyElement {
    let width = layout.column_width;
    let ux = lane_center_x(layout.head_lane);
    let has_head = layout.head_index.is_some();
    let uncommitted_color = palette.modified;
    let canvas_bg = palette.canvas_bg;

    let el = canvas(
        move |bounds, _window, _cx| bounds,
        move |bounds, _, window, _cx| {
            let origin = bounds.origin;
            let cy = row_center_y();
            let center = point(origin.x + px(ux), origin.y + px(cy));

            // 若当前切片存在 HEAD 节点，则向下绘制连接至 HEAD 的虚线
            if has_head {
                let mut dash = PathBuilder::stroke(px(1.6)).dash_array(&[px(3.0), px(3.0)]);
                dash.move_to(point(center.x, origin.y + px(cy + NODE_RADIUS + 1.5)));
                dash.line_to(point(center.x, origin.y + px(ROW_HEIGHT)));
                if let Ok(path) = dash.build() {
                    window.paint_path(path, uncommitted_color);
                }
            }

            // 实心画布底色遮罩，避免虚线穿透圆环中心
            paint_filled_circle(window, center, NODE_RADIUS + 1.0, canvas_bg);

            // 空心虚线圆环（用两段 180° 圆弧闭合圆路径）
            let r = NODE_RADIUS + 0.6;
            let mut ring = PathBuilder::stroke(px(1.7)).dash_array(&[px(2.6), px(2.0)]);
            let top = point(center.x, center.y - px(r));
            let bottom = point(center.x, center.y + px(r));
            let radii = point(px(r), px(r));
            ring.move_to(top);
            ring.arc_to(radii, px(0.0), false, true, bottom);
            ring.arc_to(radii, px(0.0), false, true, top);
            ring.close();
            if let Ok(path) = ring.build() {
                window.paint_path(path, uncommitted_color);
            }
        },
    )
    .w(px(width))
    .h(px(ROW_HEIGHT))
    .flex_shrink_0();

    el.into_any_element()
}

/// 渲染单个真实提交行左侧的矢量拓扑画布单元
pub fn render_graph_cell(
    layout: &GraphLayout,
    commit_idx: usize,
    commit: &CommitNode,
    is_head: bool,
    is_selected: bool,
    has_uncommitted_row: bool,
    palette: &GitPalette,
) -> AnyElement {
    let width = layout.column_width;
    let segments = layout.segments_for_row(commit_idx).to_vec();
    let lane = commit.lane;
    let is_merge = commit.parent_shas.len() > 1;
    let head_idx = layout.head_index;
    let head_lane = layout.head_lane;
    let palette_copy = *palette;

    let el = canvas(
        move |bounds, _window, _cx| bounds,
        move |bounds, _, window, _cx| {
            let origin = bounds.origin;
            let cy = row_center_y();

            // Pass 1：先绘制次轨道/分叉/汇回连线，再绘制 0 号主干直线避免主干被割裂
            for seg in &segments {
                if !seg.is_main_trunk {
                    paint_edge_segment(window, origin, *seg, &palette_copy);
                }
            }
            for seg in &segments {
                if seg.is_main_trunk {
                    paint_edge_segment(window, origin, *seg, &palette_copy);
                }
            }

            // Pass 2：若顶部存在「未提交变更」行且本行位于 HEAD 之上或正是 HEAD 行，绘制虚线轨道
            if has_uncommitted_row && let Some(h_idx) = head_idx && commit_idx <= h_idx {
                let ux = lane_center_x(head_lane);
                let y_end = if commit_idx == h_idx { cy } else { ROW_HEIGHT };
                let mut dash = PathBuilder::stroke(px(1.6)).dash_array(&[px(3.0), px(3.0)]);
                dash.move_to(point(origin.x + px(ux), origin.y));
                dash.line_to(point(origin.x + px(ux), origin.y + px(y_end)));
                if let Ok(path) = dash.build() {
                    window.paint_path(path, palette_copy.modified);
                }
            }

            // Pass 3：绘制当前行提交节点圆形及 canvas_bg 隔离描边
            let center = point(origin.x + px(lane_center_x(lane)), origin.y + px(cy));
            let node_color = lane_color(lane, &palette_copy);
            let base_r = if is_merge {
                MERGE_NODE_RADIUS
            } else {
                NODE_RADIUS
            };

            if is_head {
                paint_filled_circle(window, center, base_r + 3.4, with_alpha(node_color, 0.24));
                paint_ring_circle(
                    window,
                    center,
                    base_r + 1.8,
                    1.1,
                    with_alpha(node_color, 0.65),
                );
            } else if is_selected {
                paint_filled_circle(window, center, base_r + 2.4, with_alpha(node_color, 0.20));
            }

            if is_merge {
                // Merge 节点：背景隔离描边 -> 车道色外环 -> canvas_bg 内环 -> 车道色实心核
                paint_filled_circle(window, center, MERGE_NODE_RADIUS + 1.2, palette_copy.canvas_bg);
                paint_filled_circle(window, center, MERGE_NODE_RADIUS, node_color);
                paint_filled_circle(window, center, MERGE_NODE_RADIUS - 1.75, palette_copy.canvas_bg);
                paint_filled_circle(window, center, 1.45, node_color);
            } else {
                // 普通节点：canvas_bg 隔离描边 -> 车道色实心圆 -> HEAD 内高光核
                paint_filled_circle(window, center, NODE_RADIUS + 1.15, palette_copy.canvas_bg);
                paint_filled_circle(window, center, NODE_RADIUS, node_color);
                if is_head {
                    paint_filled_circle(window, center, 1.5, palette_copy.canvas_bg);
                }
            }
        },
    )
    .w(px(width))
    .h(px(ROW_HEIGHT))
    .flex_shrink_0();

    el.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use shunt_core::CommitGraphConnection;

    fn mk_commit(sha: &str, lane: usize, connections: Vec<CommitGraphConnection>) -> CommitNode {
        let short_sha: String = sha.chars().take(7).collect();
        CommitNode {
            sha: sha.to_string(),
            short_sha,
            summary: "test".to_string(),
            message: "test".to_string(),
            author_name: "Tester".to_string(),
            author_email: "t@example.com".to_string(),
            timestamp: 0,
            parent_shas: connections.iter().map(|c| c.parent_sha.clone()).collect(),
            lane,
            connections,
            refs: Vec::new(),
        }
    }

    #[test]
    fn test_graph_column_width_and_split_cubic() {
        assert_eq!(graph_column_width(0), 2.0 * LANE_WIDTH + LANE_OFFSET + 10.0);
        assert_eq!(graph_column_width(3), 4.0 * LANE_WIDTH + LANE_OFFSET + 10.0);

        let cy = row_center_y();
        let cp = ROW_HEIGHT * 0.52;
        let (top, bot) = split_cubic_half(
            (14.0, cy),
            (14.0, cy + cp),
            (30.0, ROW_HEIGHT + cy - cp),
            (30.0, ROW_HEIGHT + cy),
        );
        assert!((top.p3.1 - ROW_HEIGHT).abs() < 1e-4);
        assert!((bot.p0.1 - ROW_HEIGHT).abs() < 1e-4);
        assert!((top.p3.0 - 22.0).abs() < 1e-4);
    }

    #[test]
    fn test_layout_build_branch_merge_and_dangling() {
        let commits = vec![
            mk_commit(
                "c0",
                0,
                vec![
                    CommitGraphConnection {
                        parent_sha: "c2".to_string(),
                        from_lane: 0,
                        to_lane: 0,
                    },
                    CommitGraphConnection {
                        parent_sha: "c1".to_string(),
                        from_lane: 0,
                        to_lane: 1,
                    },
                ],
            ),
            mk_commit(
                "c1",
                1,
                vec![CommitGraphConnection {
                    parent_sha: "c2".to_string(),
                    from_lane: 1,
                    to_lane: 0,
                }],
            ),
            mk_commit(
                "c2",
                0,
                vec![CommitGraphConnection {
                    parent_sha: "missing".to_string(),
                    from_lane: 0,
                    to_lane: 0,
                }],
            ),
        ];

        let layout = GraphLayout::build(&commits, Some("c0"));
        assert_eq!(layout.max_lane, 1);
        assert_eq!(layout.head_index, Some(0));
        assert_eq!(layout.head_lane, 0);
        // c0 应有主干出线 + 分出贝塞尔上半段
        assert_eq!(layout.segments_for_row(0).len(), 2);
        // c1 应有主干穿过 + 分出贝塞尔下半段 + 汇回贝塞尔上半段
        assert_eq!(layout.segments_for_row(1).len(), 3);
        // c2 应有主干入线 + 汇回贝塞尔下半段 + 悬空延续线
        assert_eq!(layout.segments_for_row(2).len(), 3);
    }
}
