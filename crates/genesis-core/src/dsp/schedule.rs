//! Recognize an ordinary terminal amplitude chain by port connectivity, never
//! by genome ID. Other graphs retain the interpreter and original state slots.
use super::{flush, remaining_fraction, Voice};
use crate::ir::{Operator, Plan};

pub(super) struct AmpTail {
    pub body: usize,
    env_position: usize,
    carrier: usize,
    output: usize,
}

impl AmpTail {
    pub fn prepare(plan: &mut Plan) -> Option<Self> {
        let [output, right] = plan.stereo;
        if output != right {
            return None;
        }
        let live = plan.active();
        let by_slot = |slot| live.iter().find(|ix| ix.slot == slot);
        let last = by_slot(output)?;
        let [first_vca, velocity] = last.inputs;
        let first = by_slot(first_vca)?;
        let [carrier, env] = first.inputs;
        let env_op = by_slot(env)?;
        let gate = env_op.inputs[0];
        if !matches!(last.operator, Operator::Vca)
            || !matches!(first.operator, Operator::Vca)
            || !matches!(by_slot(velocity)?.operator, Operator::Velocity)
            || !matches!(env_op.operator, Operator::Adsr { .. })
            || !matches!(by_slot(gate)?.operator, Operator::Gate)
        {
            return None;
        }
        let uses = |slot| {
            live.iter()
                .map(|op| {
                    op.inputs[..op.operator.inputs().len()]
                        .iter()
                        .filter(|src| **src == slot)
                        .count()
                })
                .sum::<usize>()
        };
        if uses(first_vca) != 1 || uses(env) != 1 || uses(velocity) != 1 {
            return None;
        }
        let mut removed = vec![output, first_vca, velocity, env];
        if uses(gate) == 1 {
            removed.push(gate);
        }
        let count = live.len();
        let body = count - removed.len();
        // Stable partition preserves every dependency in the retained schedule.
        plan.instructions[..count].sort_by_key(|op| removed.contains(&op.slot));
        let env_position = plan.instructions[..count]
            .iter()
            .position(|op| op.slot == env)?;
        Some(Self {
            body,
            env_position,
            carrier,
            output,
        })
    }
    #[inline]
    pub fn finish(&self, voice: &mut Voice, plan: &Plan, age: f32, release_age: f32) {
        let env = &plan.instructions[self.env_position];
        let Operator::Adsr {
            attack,
            decay,
            sustain,
            release,
        } = env.operator
        else {
            unreachable!()
        };
        let state = &mut voice.state[env.slot].value;
        let envelope = if voice.held {
            *state = if age < attack {
                age / attack
            } else {
                sustain + (1.0 - sustain) * remaining_fraction(age - attack, decay)
            };
            *state
        } else {
            *state * remaining_fraction(release_age, release)
        };
        // Preserve intermediate f32 rounding, denormal guards and the output
        // scratch slot read by the existing voice-steal release ramp.
        voice.scratch[self.output] =
            flush(flush(voice.scratch[self.carrier] * flush(envelope)) * voice.velocity);
    }
}
