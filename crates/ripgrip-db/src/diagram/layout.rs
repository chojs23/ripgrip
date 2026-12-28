//! Finds a place for every box, so that the lines between them are easy to follow.
//!
//! This is the usual way to draw a graph in layers: a table stands to the right of those
//! it refers to. A line that has to pass a layer takes a lane in it, like a very flat box.
//! Then the boxes of each layer are put into an order with few crossings, and moved up and
//! down until the lines are as straight as the order allows.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
};

use super::Point;

const GAP_X: f32 = 70.;
const GAP_Y: f32 = 28.;
/// Between a line and what is above or below it.
const LANE: f32 = 12.;
/// Between groups of tables that have nothing to do with each other.
const GROUP_GAP: f32 = 60.;
/// Width to height of the whole, as that of a window.
const SHAPE: f32 = 1.6;
const ROUNDS: usize = 24;

pub struct Edge {
    pub child: usize,
    pub parent: usize,
    /// Where the line touches the boxes, from their tops.
    pub child_port: f32,
    pub parent_port: f32,
}

pub struct Arranged {
    pub places: Vec<Point>,
    /// The points between the two boxes of each edge, from the child on.
    pub ways: Vec<Vec<Point>>,
}

pub fn arrange(sizes: &[(f32, f32)], edges: &[Edge]) -> Arranged {
    let mut arranged =
        Arranged { places: vec![Point { x: 0., y: 0. }; sizes.len()], ways: vec![Vec::new(); edges.len()] };
    let (single, linked): (Vec<_>, Vec<_>) = groups(sizes.len(), edges).into_iter().partition(|g| g.len() == 1);
    let mut blocks: Vec<Block> = linked.iter().map(|group| layered(group, sizes, edges)).collect();
    blocks.sort_by(|a, b| b.height.total_cmp(&a.height));

    let single: Vec<usize> = single.into_iter().flatten().collect();
    let area = |(width, height): (f32, f32), gap: f32| (width + gap) * (height + gap);
    let linked_area: f32 = blocks.iter().map(|block| area((block.width, block.height), GROUP_GAP)).sum();
    let single_area: f32 = single.iter().map(|&index| area(sizes[index], GAP_Y)).sum();
    let widest = blocks.iter().map(|block| block.width).fold(0., f32::max);
    let width = widest.max(((linked_area + single_area) * SHAPE).sqrt());
    if !single.is_empty() {
        blocks.push(stacked(&single, sizes, width));
    }

    // Like words in lines of text.
    let (mut x, mut y, mut line_height) = (0., 0., 0_f32);
    for block in blocks {
        if x > 0. && x + block.width > width {
            (x, y, line_height) = (0., y + line_height + GROUP_GAP, 0.);
        }
        let shift = |point: Point| Point { x: point.x + x, y: point.y + y };
        for (index, place) in block.places {
            arranged.places[index] = shift(place);
        }
        for (index, way) in block.ways {
            arranged.ways[index] = way.into_iter().map(shift).collect();
        }
        x += block.width + GROUP_GAP;
        line_height = line_height.max(block.height);
    }
    arranged
}

/// A part of the diagram, from its own upper left corner.
struct Block {
    places: Vec<(usize, Point)>,
    ways: Vec<(usize, Vec<Point>)>,
    width: f32,
    height: f32,
}

/// Boxes that are connected, directly or through others.
fn groups(count: usize, edges: &[Edge]) -> Vec<Vec<usize>> {
    let mut leader: Vec<usize> = (0..count).collect();
    fn find(leader: &mut [usize], mut index: usize) -> usize {
        while leader[index] != index {
            leader[index] = leader[leader[index]];
            index = leader[index];
        }
        index
    }
    for edge in edges {
        let (a, b) = (find(&mut leader, edge.child), find(&mut leader, edge.parent));
        leader[a.max(b)] = a.min(b);
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..count {
        groups.entry(find(&mut leader, index)).or_default().push(index);
    }
    groups.into_values().collect()
}

/// Boxes without lines, in columns of about the same height.
fn stacked(boxes: &[usize], sizes: &[(f32, f32)], width: f32) -> Block {
    let widest = boxes.iter().map(|&index| sizes[index].0).fold(0., f32::max);
    let count = (((width + GAP_Y) / (widest + GAP_Y)) as usize).clamp(1, boxes.len());
    let mut heights = vec![0_f32; count];
    let mut places = Vec::new();
    for &index in boxes {
        let column = (0..count).min_by(|&a, &b| heights[a].total_cmp(&heights[b])).expect("there is a column");
        places.push((index, Point { x: column as f32 * (widest + GAP_Y), y: heights[column] }));
        heights[column] += sizes[index].1 + GAP_Y;
    }
    let height = heights.into_iter().fold(0., f32::max) - GAP_Y;
    Block { places, ways: Vec::new(), width: count as f32 * (widest + GAP_Y) - GAP_Y, height }
}

// ----------------------------------------------------------------------------
// Connected boxes
// ----------------------------------------------------------------------------

/// A box in a layer, or the lane of a line that passes it.
struct Spot {
    layer: usize,
    height: f32,
    is_lane: bool,
    y: f32,
    /// The ends of lines to the layer before and after: the other spot, and where the line
    /// touches this one and the other one.
    left: Vec<(usize, f32, f32)>,
    right: Vec<(usize, f32, f32)>,
}

impl Spot {
    fn new(layer: usize, height: f32, is_lane: bool) -> Self {
        Self { layer, height, is_lane, y: 0., left: Vec::new(), right: Vec::new() }
    }

    /// Where a line touches it, from 0 at the top to 1.
    fn fraction(&self, port: f32) -> f32 {
        if self.is_lane { 0.5 } else { (port / self.height).clamp(0., 1.) }
    }
}

fn layered(group: &[usize], sizes: &[(f32, f32)], edges: &[Edge]) -> Block {
    let local: HashMap<usize, usize> = group.iter().enumerate().map(|(local, &index)| (index, local)).collect();
    let inner = edges.iter().enumerate().filter(|(_, edge)| edge.child != edge.parent);
    let inner: Vec<(usize, usize, usize, &Edge)> = inner
        .filter_map(|(index, edge)| Some((index, *local.get(&edge.child)?, *local.get(&edge.parent)?, edge)))
        .collect();
    let sizes: Vec<(f32, f32)> = group.iter().map(|&index| sizes[index]).collect();
    let pairs: Vec<(usize, usize)> = inner.iter().map(|(_, child, parent, _)| (*child, *parent)).collect();
    let layer = choose_layers(&sizes, &pairs);
    let mut spots: Vec<Spot> =
        layer.iter().zip(&sizes).map(|(&layer, (_, height))| Spot::new(layer, *height, false)).collect();

    // Lines from the same column share their lanes, and part where they have to.
    let mut lanes: HashMap<(usize, u32, usize), usize> = HashMap::new();
    let mut connect = |spots: &mut Vec<Spot>, (left, left_port): (usize, f32), (right, right_port): (usize, f32)| {
        let (mut last, mut port, mut passed) = (left, left_port, Vec::new());
        for layer in spots[left].layer + 1..spots[right].layer {
            let lane = *lanes.entry((left, left_port.to_bits(), layer)).or_insert_with(|| {
                let lane = spots.len();
                spots.push(Spot::new(layer, 0., true));
                spots[last].right.push((lane, port, 0.));
                spots[lane].left.push((last, 0., port));
                lane
            });
            passed.push(lane);
            (last, port) = (lane, 0.);
        }
        spots[last].right.push((right, port, right_port));
        spots[right].left.push((last, right_port, port));
        passed
    };
    let passed: Vec<Vec<usize>> = inner
        .iter()
        .map(|(_, child, parent, edge)| {
            let (child, parent) = ((*child, edge.child_port), (*parent, edge.parent_port));
            let is_turned = layer[child.0] < layer[parent.0];
            if is_turned { connect(&mut spots, child, parent) } else { connect(&mut spots, parent, child) }
        })
        .collect();

    let mut layers = vec![Vec::new(); layer.iter().max().map_or(0, |last| last + 1)];
    for (index, spot) in spots.iter().enumerate() {
        layers[spot.layer].push(index);
    }
    // The boxes that share a line gather around its lane. With the lane below them, each layer of tables
    // that refer to the same one would hang lower than the last.
    for layer in &mut layers {
        let lanes = layer.iter().filter(|&&index| spots[index].is_lane).count();
        let middle = (layer.len() - lanes) / 2;
        layer[middle..].rotate_right(lanes);
    }
    untangle(&mut layers, &spots);
    straighten(&layers, &mut spots);

    // Each layer is as wide as its widest box, and many lines need more room to turn.
    let mut columns: Vec<(f32, f32)> = Vec::new();
    let mut x = 0.;
    for layer in &layers {
        let width = layer.iter().filter_map(|&index| sizes.get(index)).map(|size| size.0).fold(0., f32::max);
        let lines: usize = layer.iter().map(|&index| spots[index].right.len()).sum();
        columns.push((x, x + width));
        x += width + GAP_X + (10. * (lines as f32).sqrt()).min(90.);
    }
    let top = spots.iter().map(|spot| spot.y).fold(f32::MAX, f32::min);
    let bottom = spots.iter().map(|spot| spot.y + spot.height).fold(f32::MIN, f32::max);

    let place = |index: usize| Point { x: columns[spots[index].layer].0, y: spots[index].y - top };
    let ways = inner.iter().zip(&passed).map(|((index, child, parent, edge), passed)| {
        let is_turned = layer[*child] < layer[*parent];
        let (left, port) = if is_turned { (*child, edge.child_port) } else { (*parent, edge.parent_port) };
        // A line only turns between two layers, also when it comes from a narrow box.
        let mut way = vec![Point { x: columns[layer[left]].1, y: place(left).y + port }];
        for &lane in passed {
            let (start, end) = columns[spots[lane].layer];
            let y = place(lane).y;
            way.extend([Point { x: start, y }, Point { x: end, y }]);
        }
        if !is_turned {
            way.reverse();
        }
        (*index, way)
    });
    Block {
        ways: ways.collect(),
        places: group.iter().enumerate().map(|(local, &index)| (index, place(local))).collect(),
        width: columns.last().map_or(0., |column| column.1),
        height: bottom - top,
    }
}

/// Puts every child behind its parents. A layer that gets too high goes on in the next one,
/// because dozens of tables can refer to the same one.
fn choose_layers(sizes: &[(f32, f32)], pairs: &[(usize, usize)]) -> Vec<usize> {
    let count = sizes.len();
    let (mut parents, mut children) = (vec![Vec::new(); count], vec![Vec::new(); count]);
    for &(child, parent) in pairs {
        if !parents[child].contains(&parent) {
            parents[child].push(parent);
            children[parent].push(child);
        }
    }
    let area: f32 = sizes.iter().map(|(width, height)| (width + GAP_X) * (height + GAP_Y)).sum();
    let tallest = sizes.iter().map(|size| size.1).fold(0., f32::max);
    let limit = tallest.max((area / SHAPE).sqrt() * 1.2);

    let mut layer: Vec<Option<usize>> = vec![None; count];
    let mut filled: Vec<f32> = Vec::new();
    let mut waiting: Vec<usize> = parents.iter().map(Vec::len).collect();
    let fits = |filled: &[f32], at: usize, height: f32| {
        filled.get(at).is_none_or(|used| *used == 0. || used + height <= limit)
    };
    for _ in 0..count {
        // In a circle of tables, every one waits for another. The one that waits for the
        // fewest goes first then.
        let left = (0..count).filter(|&index| layer[index].is_none());
        let next = left.min_by_key(|&index| (waiting[index], Reverse(children[index].len()), index));
        let next = next.expect("one is placed in each round");
        let known = parents[next].iter().chain(&children[next]).filter_map(|&other| layer[other]);
        let first = known.max().map_or(0, |last| last + 1);
        let height = sizes[next].1 + GAP_Y;
        let at = (first..).find(|&at| fits(&filled, at, height)).expect("a new layer is empty");
        filled.resize(filled.len().max(at + 1), 0.);
        filled[at] += height;
        layer[next] = Some(at);
        children[next].iter().for_each(|&child| waiting[child] -= 1);
    }
    let mut layer: Vec<usize> = layer.into_iter().flatten().collect();

    // A table that refers to no other can stand right in front of its first child.
    for index in (0..count).filter(|&index| parents[index].is_empty()) {
        let Some(first) = children[index].iter().map(|&child| layer[child]).min() else { continue };
        let height = sizes[index].1 + GAP_Y;
        let better = (layer[index] + 1..first).rev().find(|&at| fits(&filled, at, height));
        // An empty layer would be left behind otherwise.
        if let Some(at) = better.filter(|_| filled[layer[index]] > height + 1.) {
            filled[layer[index]] -= height;
            filled[at] += height;
            layer[index] = at;
        }
    }
    layer
}

/// Sorts each layer by the mean position of what its spots are connected to, back and
/// forth, and keeps the order with the fewest crossings.
fn untangle(layers: &mut Vec<Vec<usize>>, spots: &[Spot]) {
    let mut now = layers.clone();
    let mut position = vec![0.; spots.len()];
    let place = |position: &mut [f32], layer: &[usize]| {
        for (index, &spot) in layer.iter().enumerate() {
            position[spot] = index as f32;
        }
    };
    now.iter().for_each(|layer| place(&mut position, layer));
    let mut fewest = crossings(&now, spots, &position);
    for round in 0..ROUNDS {
        if fewest == 0 {
            break;
        }
        let is_forward = round % 2 == 0;
        for step in 1..now.len() {
            let at = if is_forward { step } else { now.len() - 1 - step };
            let other_length = now[if is_forward { at - 1 } else { at + 1 }].len() as f32;
            let length = now[at].len() as f32;
            let wish = |&spot: &usize| {
                let ends = if is_forward { &spots[spot].left } else { &spots[spot].right };
                let sum: f32 =
                    ends.iter().map(|(other, _, port)| position[*other] + spots[*other].fraction(*port)).sum();
                match ends.len() {
                    0 => (position[spot] + 0.5) / length,
                    count => sum / count as f32 / other_length,
                }
            };
            let mut wishes: Vec<(f32, usize)> = now[at].iter().map(|spot| (wish(spot), *spot)).collect();
            wishes.sort_by(|a, b| a.0.total_cmp(&b.0));
            now[at] = wishes.into_iter().map(|(_, spot)| spot).collect();
            place(&mut position, &now[at]);
        }
        let count = crossings(&now, spots, &position);
        if count < fewest {
            fewest = count;
            layers.clone_from(&now);
        }
    }
}

fn crossings(layers: &[Vec<usize>], spots: &[Spot], position: &[f32]) -> usize {
    let at = |spot: usize, port: f32| position[spot] + spots[spot].fraction(port) * 0.99;
    let mut count = 0;
    for layer in layers {
        let lines = layer.iter().flat_map(|&spot| {
            spots[spot].right.iter().map(move |(other, port, other_port)| (at(spot, *port), at(*other, *other_port)))
        });
        let mut lines: Vec<(f32, f32)> = lines.collect();
        lines.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        // Two lines cross if their ends are in another order than their starts.
        let mut ends: Vec<f32> = Vec::with_capacity(lines.len());
        for (_, end) in lines {
            let before = ends.partition_point(|other| *other <= end);
            count += ends.len() - before;
            ends.insert(before, end);
        }
    }
    count
}

/// Moves the spots up and down towards what they are connected to. Their order stays.
fn straighten(layers: &[Vec<usize>], spots: &mut [Spot]) {
    for layer in layers {
        let mut y = 0.;
        for pair in 0..layer.len() {
            spots[layer[pair]].y = y;
            y += layer.get(pair + 1).map_or(0., |&next| distance(&spots[layer[pair]], &spots[next]));
        }
    }
    for round in 0..ROUNDS {
        for step in 0..layers.len() {
            let layer = &layers[if round % 2 == 0 { step } else { layers.len() - 1 - step }];
            settle(layer, spots);
        }
    }
}

/// How far the tops of two neighbours have to be apart.
fn distance(upper: &Spot, lower: &Spot) -> f32 {
    upper.height + if upper.is_lane || lower.is_lane { LANE } else { GAP_Y }
}

/// Gives every spot of a layer the place it wants. Those that want the same room share the
/// difference, so that all of them together are as close as possible.
fn settle(layer: &[usize], spots: &mut [Spot]) {
    /// Spots that touch each other, with the place that they want on average.
    struct Cluster {
        wish: f32,
        weight: f32,
        count: usize,
    }
    let (mut clusters, mut offsets): (Vec<Cluster>, Vec<f32>) = (Vec::new(), Vec::new());
    let mut offset = 0.;
    for (index, &spot) in layer.iter().enumerate() {
        if index > 0 {
            offset += distance(&spots[layer[index - 1]], &spots[spot]);
        }
        offsets.push(offset);
        let this = &spots[spot];
        let ends = this.left.iter().chain(&this.right);
        let sum: f32 = ends.map(|(other, port, other_port)| spots[*other].y + other_port - port).sum();
        let count = (this.left.len() + this.right.len()) as f32;
        let wish = if count > 0. { sum / count } else { this.y };
        // A line with a bend looks worse than one that arrives from above.
        let weight = if this.is_lane { 4. } else { 1. };
        let mut last = Cluster { wish: wish - offset, weight, count: 1 };
        while let Some(before) = clusters.pop_if(|before| before.wish > last.wish) {
            let weight = before.weight + last.weight;
            let wish = (before.wish * before.weight + last.wish * last.weight) / weight;
            last = Cluster { wish, weight, count: before.count + last.count };
        }
        clusters.push(last);
    }
    let places = clusters.iter().flat_map(|cluster| std::iter::repeat_n(cluster.wish, cluster.count));
    for ((&spot, place), offset) in layer.iter().zip(places).zip(offsets) {
        spots[spot].y = place + offset;
    }
}
