use ratatui::layout::Rect;

const COLUMN_GAP: u16 = 1;
const MAX_WIDTH: u16 = 200;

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

#[derive(Clone, Copy, Default)]
struct TileColumn {
    width: u16,
    height: u16,
}

/// Where each tile sits: its column and its top within that column.
struct Stack {
    columns: Vec<TileColumn>,
    placed: Vec<(usize, u16)>,
}

/// Masonry: the most columns that fit in at most `MAX_WIDTH`, each as
/// wide as its widest tile, centered; each column is centered
/// vertically. Returns one rect per size.
pub fn arrange(sizes: &[TileSize], area: Rect) -> Vec<Rect> {
    let room = area.width.min(MAX_WIDTH);
    let Some(Stack { columns, placed }) = (1..=sizes.len())
        .rev()
        .map(|count| stack(sizes, count))
        .find(|stack| {
            total_width(&stack.columns) <= room || stack.columns.len() == 1
        })
    else {
        return Vec::new();
    };
    let width = total_width(&columns);
    let mut lefts = Vec::with_capacity(columns.len());
    let mut x = area.x + area.width.saturating_sub(width) / 2;
    for column in &columns {
        lefts.push(x);
        x = x.saturating_add(column.width + COLUMN_GAP);
    }
    placed
        .iter()
        .zip(sizes)
        .map(|(&(index, top), size)| {
            let column = columns[index];
            let y = area
                .y
                .saturating_add(area.height.saturating_sub(column.height) / 2)
                .saturating_add(top);
            Rect::new(lefts[index], y, column.width, size.height)
                .intersection(area)
        })
        .collect()
}

/// Each tile, in order, drops into the shortest of `count` columns.
fn stack(sizes: &[TileSize], count: usize) -> Stack {
    let mut columns = vec![TileColumn::default(); count];
    let placed = sizes
        .iter()
        .map(|size| {
            let (index, column) = columns
                .iter_mut()
                .enumerate()
                .min_by_key(|(_, column)| column.height)
                .expect("count is at least one");
            let top = column.height;
            column.height = top.saturating_add(size.height);
            column.width = column.width.max(size.width);
            (index, top)
        })
        .collect();
    Stack { columns, placed }
}

fn total_width(columns: &[TileColumn]) -> u16 {
    let gaps = COLUMN_GAP * (columns.len() as u16).saturating_sub(1);
    columns
        .iter()
        .map(|column| column.width)
        .fold(gaps, u16::saturating_add)
}

/// The tile nearest `from` in the given direction, if any.
pub fn neighbor(
    tiles: &[Rect],
    from: usize,
    toward: Direction,
) -> Option<usize> {
    nearest(tiles, from, toward, |_| true)
}

/// The span nearest `from` in the given direction; sideways moves
/// stay on its row.
pub fn step(spans: &[Rect], from: usize, toward: Direction) -> Option<usize> {
    let origin = spans.get(from)?;
    nearest(spans, from, toward, |span| match toward {
        Direction::Left | Direction::Right => {
            span.top() < origin.bottom() && origin.top() < span.bottom()
        }
        Direction::Up | Direction::Down => true,
    })
}

fn nearest(
    rects: &[Rect],
    from: usize,
    toward: Direction,
    allowed: impl Fn(&Rect) -> bool,
) -> Option<usize> {
    let origin = rects.get(from)?;
    rects
        .iter()
        .enumerate()
        .filter(|&(index, rect)| index != from && allowed(rect))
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
