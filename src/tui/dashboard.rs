use ratatui::layout::Rect;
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

#[derive(Clone, Default)]
struct TileColumn {
    members: Vec<usize>,
    width: u16,
    height: u16,
}

/// Clusters tiles around the center of `area` as if under gravity.
/// Every column count is tried, filling the shortest column first;
/// the winner overflows the height least, then has the shape
/// closest to the area's. Columns are ordered tallest in the middle
/// and each stack is centered vertically. Returns one rect per
/// size, in input order.
pub fn arrange(sizes: &[TileSize], area: Rect) -> Vec<Rect> {
    let candidates = (1..=sizes.len()).map(|count| {
        let mut columns = vec![TileColumn::default(); count];
        for (index, size) in sizes.iter().enumerate() {
            let Some(shortest) = columns.iter_mut().min_by_key(|c| c.height)
            else {
                continue;
            };
            shortest.members.push(index);
            shortest.height = shortest.height.saturating_add(size.height);
            shortest.width = shortest.width.max(size.width).min(area.width);
        }
        columns
    });
    let total_width = |columns: &[TileColumn]| {
        let gaps = COLUMN_GAP * (columns.len() as u16).saturating_sub(1);
        columns
            .iter()
            .map(|c| c.width)
            .fold(gaps, u16::saturating_add)
    };
    let shape = |width: u16, height: u16| {
        (f64::from(width.max(1)) / f64::from(height.max(1))).ln()
    };
    let score = |columns: &Vec<TileColumn>| {
        let height = columns.iter().map(|c| c.height).max().unwrap_or(0);
        let overflow = height.saturating_sub(area.height);
        let mismatch = (shape(total_width(columns), height)
            - shape(area.width, area.height))
        .abs();
        (overflow, mismatch)
    };
    let Some(mut best) = candidates
        .filter(|columns| {
            columns.len() == 1 || total_width(columns) <= area.width
        })
        .min_by(|a, b| {
            let ((a_over, a_shape), (b_over, b_shape)) = (score(a), score(b));
            a_over.cmp(&b_over).then(a_shape.total_cmp(&b_shape))
        })
    else {
        return Vec::new();
    };
    best.sort_by_key(|column| std::cmp::Reverse(column.height));
    let mut ordered = VecDeque::new();
    for (rank, column) in best.into_iter().enumerate() {
        match rank % 2 {
            0 => ordered.push_back(column),
            _ => ordered.push_front(column),
        }
    }
    let ordered = Vec::from(ordered);
    let mut x = area.x + area.width.saturating_sub(total_width(&ordered)) / 2;
    let mut placed = vec![Rect::default(); sizes.len()];
    for column in &ordered {
        let mut y = area.y + area.height.saturating_sub(column.height) / 2;
        for &index in &column.members {
            let tile = Rect::new(x, y, column.width, sizes[index].height);
            placed[index] = tile.intersection(area);
            y = y.saturating_add(sizes[index].height);
        }
        x = x.saturating_add(column.width + COLUMN_GAP);
    }
    placed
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
