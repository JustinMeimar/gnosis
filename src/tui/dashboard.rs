use ratatui::layout::Rect;
use std::cmp::Ordering;
use std::collections::VecDeque;

const COLUMN_GAP: u16 = 1;

/// The room a tile wants to show all of its content.
pub struct TileSize {
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Copy)]
pub enum Direction {
    Left,
    Down,
    Up,
    Right,
}

/// Terminal cells are about twice as tall as they are wide, so a
/// circle on screen is twice as many columns as rows.
const CIRCLE_ASPECT: f64 = 2.0;

#[derive(Clone, Default)]
struct TileColumn {
    members: Vec<usize>,
    width: u16,
    height: u16,
}

/// Builds a circle out of tiles: each column count is tried, with
/// tiles dealt to columns so heights follow a circle's profile,
/// tallest in the middle. Within a column the widest tiles sit at
/// its middle, every tile hugging the circle's vertical axis. The winner
/// overflows the height least, then is roundest. Returns one rect
/// per size, in input order.
pub fn arrange(sizes: &[TileSize], area: Rect) -> Vec<Rect> {
    let Some(columns) = (1..=sizes.len())
        .map(|count| deal(sizes, count, area.width))
        .filter(|columns| {
            columns.len() == 1 || total_width(columns) <= area.width
        })
        .min_by(|a, b| {
            let ((a_over, a_round), (b_over, b_round)) =
                (score(a, area), score(b, area));
            a_over.cmp(&b_over).then(a_round.total_cmp(&b_round))
        })
    else {
        return Vec::new();
    };
    let mut x = area.x + area.width.saturating_sub(total_width(&columns)) / 2;
    let mut placed = vec![Rect::default(); sizes.len()];
    for (rank, column) in columns.iter().enumerate() {
        let side = (2 * rank + 1).cmp(&columns.len());
        let mut y = area.y + area.height.saturating_sub(column.height) / 2;
        for &index in &column.members {
            let TileSize { width, height } = sizes[index];
            let width = width.min(column.width);
            let slack = column.width - width;
            let left = match side {
                Ordering::Less => x + slack,
                Ordering::Equal => x + slack / 2,
                Ordering::Greater => x,
            };
            placed[index] = Rect::new(left, y, width, height).intersection(area);
            y = y.saturating_add(height);
        }
        x = x.saturating_add(column.width + COLUMN_GAP);
    }
    placed
}

/// Tallest tiles first, each to the column furthest below its share
/// of a circle's height profile; then each column's members are
/// ordered widest in the middle.
fn deal(sizes: &[TileSize], count: usize, max_width: u16) -> Vec<TileColumn> {
    let profile: Vec<f64> = (0..count)
        .map(|k| chord((2 * k + 1) as f64 / count as f64 - 1.0))
        .collect();
    let profile_sum: f64 = profile.iter().sum();
    let total: f64 = sizes.iter().map(|size| f64::from(size.height)).sum();
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&index| std::cmp::Reverse(sizes[index].height));
    let mut columns = vec![TileColumn::default(); count];
    for index in order {
        let deficit = |k: usize| {
            profile[k] / profile_sum * total - f64::from(columns[k].height)
        };
        let Some(neediest) =
            (0..count).max_by(|&a, &b| deficit(a).total_cmp(&deficit(b)))
        else {
            continue;
        };
        let column = &mut columns[neediest];
        column.members.push(index);
        column.height = column.height.saturating_add(sizes[index].height);
        column.width = column.width.max(sizes[index].width).min(max_width);
    }
    for column in &mut columns {
        column
            .members
            .sort_by_key(|&index| std::cmp::Reverse(sizes[index].width));
        column.members = middle_out(&column.members);
    }
    columns
}

/// Items ranked largest first, rearranged so the largest sit in the
/// middle and the smallest at both ends.
fn middle_out(ranked: &[usize]) -> Vec<usize> {
    let mut ordered = VecDeque::new();
    for (rank, &item) in ranked.iter().enumerate() {
        match rank % 2 {
            0 => ordered.push_back(item),
            _ => ordered.push_front(item),
        }
    }
    Vec::from(ordered)
}

/// The half-height of a unit circle at `t` from its center, in -1..1.
fn chord(t: f64) -> f64 {
    (1.0 - t * t).max(0.0).sqrt()
}

fn total_width(columns: &[TileColumn]) -> u16 {
    let gaps = COLUMN_GAP * (columns.len() as u16).saturating_sub(1);
    columns
        .iter()
        .map(|c| c.width)
        .fold(gaps, u16::saturating_add)
}

/// Height overflow, then how far the columns stray from the circle
/// inscribed in their bounding box plus how far that box strays from
/// a circle's aspect.
fn score(columns: &[TileColumn], area: Rect) -> (u16, f64) {
    let height = columns.iter().map(|c| c.height).max().unwrap_or(0);
    let width = total_width(columns);
    let (full_width, full_height) =
        (f64::from(width.max(1)), f64::from(height.max(1)));
    let mut x = 0.0;
    let mut stray = 0.0;
    for column in columns {
        let column_width = f64::from(column.width);
        let middle = (x + column_width / 2.0) / full_width * 2.0 - 1.0;
        let ideal = full_height * chord(middle);
        stray += (f64::from(column.height) - ideal).abs() * column_width;
        x += column_width + f64::from(COLUMN_GAP);
    }
    let aspect = ((full_width / full_height).ln() - CIRCLE_ASPECT.ln()).abs();
    (
        height.saturating_sub(area.height),
        stray / (full_width * full_height) + aspect,
    )
}

/// The tile nearest `from` in the given direction, if any.
pub fn neighbor(
    tiles: &[Rect],
    from: usize,
    toward: Direction,
) -> Option<usize> {
    let origin = tiles.get(from)?;
    tiles
        .iter()
        .enumerate()
        .filter(|&(index, _)| index != from)
        .filter_map(|(index, tile)| {
            Some((distance(origin, tile, toward)?, index))
        })
        .min()
        .map(|(_, index)| index)
}

/// The rect an arrival from `origin` heading `toward` lands on:
/// nearest the edge crossed, then nearest the line of travel.
pub fn landing(rects: &[Rect], origin: Rect, toward: Direction) -> Option<usize> {
    let middle_x = origin.x + origin.width / 2;
    let middle_y = origin.y + origin.height / 2;
    rects
        .iter()
        .enumerate()
        .min_by_key(|(_, rect)| match toward {
            Direction::Down => {
                (rect.top(), beside(rect.left(), rect.right(), middle_x))
            }
            Direction::Up => (
                u16::MAX - rect.bottom(),
                beside(rect.left(), rect.right(), middle_x),
            ),
            Direction::Right => {
                (rect.left(), beside(rect.top(), rect.bottom(), middle_y))
            }
            Direction::Left => (
                u16::MAX - rect.right(),
                beside(rect.top(), rect.bottom(), middle_y),
            ),
        })
        .map(|(index, _)| index)
}

/// How far `point` lies outside the span from `start` to `end`.
fn beside(start: u16, end: u16, point: u16) -> u16 {
    point.saturating_sub(end.saturating_sub(1)) + start.saturating_sub(point)
}

/// Gap along the direction of travel, then how far `to` sits from
/// the line through `from`'s center; None when `to` is not that way.
fn distance(from: &Rect, to: &Rect, toward: Direction) -> Option<(u16, u16)> {
    let middle_x = from.x + from.width / 2;
    let middle_y = from.y + from.height / 2;
    let overlaps = from.left() < to.right() && to.left() < from.right();
    match toward {
        Direction::Right if to.left() >= from.right() => Some((
            to.left() - from.right(),
            beside(to.top(), to.bottom(), middle_y),
        )),
        Direction::Left if to.right() <= from.left() => Some((
            from.left() - to.right(),
            beside(to.top(), to.bottom(), middle_y),
        )),
        Direction::Down if overlaps && to.top() >= from.bottom() => Some((
            to.top() - from.bottom(),
            beside(to.left(), to.right(), middle_x),
        )),
        Direction::Up if overlaps && to.bottom() <= from.top() => Some((
            from.top() - to.bottom(),
            beside(to.left(), to.right(), middle_x),
        )),
        _ => None,
    }
}
