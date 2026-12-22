// SPDX-FileCopyrightText: 2026 Blackcat Informatics Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0 OR MulanPSL-2.0

//! The decimal interval automaton paired with an exact remainder.

use purrassist_core::{
    Governor, ScratchString, ScratchVec, StopReason,
    contract::{Resource, saturating_size as size},
    json::{Node, Value},
};

use super::regex::{self, Automaton, Failure, Lowered};

#[derive(Debug)]
pub(super) enum Error {
    InvalidDivisor,
    RuleSpace,
    Interval,
    Empty,
    Resource(StopReason),
}

impl From<StopReason> for Error {
    fn from(reason: StopReason) -> Self {
        Self::Resource(reason)
    }
}

/// The divisor is `modulus / 10^scale`. Integer notation can cancel every
/// factor shared by the modulus and `10^scale` before building the product.
pub(super) struct Divisor {
    modulus: usize,
    scale: usize,
    integer: bool,
}

impl Divisor {
    pub(super) fn read(node: &Node, integer: bool, governor: &mut Governor) -> Result<Self, Error> {
        let Value::Number(number) = &node.value else {
            return Err(Error::InvalidDivisor);
        };
        let text = number.as_str();
        governor.charge(Resource::Work, size(text.len()).saturating_mul(3))?;
        if text.starts_with('-') {
            return Err(Error::InvalidDivisor);
        }
        let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let digits = whole.bytes().chain(fraction.bytes());
        let leading = digits.clone().take_while(|&digit| digit == b'0').count();
        let digit_count = whole.len() + fraction.len();
        if leading == digit_count {
            return Err(Error::InvalidDivisor);
        }
        let trailing = digits
            .clone()
            .rev()
            .take_while(|&digit| digit == b'0')
            .count();
        let exponent = exponent.parse::<i64>().map_err(|_| Error::RuleSpace)?;
        let trailing = i64::try_from(trailing).map_err(|_| Error::RuleSpace)?;
        let fraction_digits = i64::try_from(fraction.len()).map_err(|_| Error::RuleSpace)?;
        let point = exponent
            .checked_add(trailing - fraction_digits)
            .ok_or(Error::RuleSpace)?;
        let trailing = usize::try_from(trailing).map_err(|_| Error::RuleSpace)?;
        let significant = digits
            .skip(leading)
            .take(digit_count - leading - trailing)
            .map(|digit| digit - b'0');
        let scale = point.min(0).unsigned_abs();
        let modulus = if integer && scale != 0 {
            integer_modulus(significant, scale, governor)?
        } else {
            read_modulus(significant)?
        };
        let modulus = if point > 0 {
            let exponent = u32::try_from(point).map_err(|_| Error::RuleSpace)?;
            let power = 10_u32.checked_pow(exponent).ok_or(Error::RuleSpace)?;
            modulus.checked_mul(power).ok_or(Error::RuleSpace)?
        } else {
            modulus
        };
        Ok(Self {
            modulus: usize::try_from(modulus).map_err(|_| Error::RuleSpace)?,
            scale: if integer {
                0
            } else {
                usize::try_from(scale).map_err(|_| Error::RuleSpace)?
            },
            integer,
        })
    }

    pub(super) fn lower(self, interval: &str, governor: &mut Governor) -> Result<Automaton, Error> {
        let source = interval_pattern(interval, governor)?;
        let Lowered::Automaton(interval) =
            regex::lower(source.as_str(), governor).map_err(interval_failure)?
        else {
            return Err(Error::Interval);
        };
        let phases = if self.integer {
            1
        } else {
            self.scale.checked_add(2).ok_or(Error::RuleSpace)?
        };
        let cells = interval
            .states
            .len()
            .checked_mul(phases)
            .and_then(|states| states.checked_mul(self.modulus))
            .filter(|&states| u32::try_from(states).is_ok())
            .ok_or(Error::RuleSpace)?;
        let edges = interval.states.iter().fold(0_u64, |total, state| {
            total.saturating_add(size(state.edges.len()))
        });
        governor.charge(
            Resource::Work,
            size(cells).saturating_add(
                edges
                    .saturating_mul(size(phases))
                    .saturating_mul(size(self.modulus))
                    .saturating_mul(12),
            ),
        )?;
        // A row has at most twelve ASCII edges. The lease covers the rows,
        // edge allocation and vector capacity while minimization borrows them.
        let _rows = governor.lease_scratch(size(cells).saturating_mul(512))?;
        let mut padding: ScratchVec<usize> = ScratchVec::new(governor);
        padding.reserve(self.scale + 1)?;
        padding.push(1 % self.modulus)?;
        for position in 0..self.scale {
            governor.charge(Resource::Work, 1)?;
            padding.push(self.advance(padding[position], 0))?;
        }
        let index = |state, phase, remainder| (state * phases + phase) * self.modulus + remainder;
        let mut rows = Vec::new();
        rows.try_reserve_exact(cells)
            .map_err(|error| allocation_error(&error))?;
        for state in &interval.states {
            for phase in 0..phases {
                let fraction = phase.saturating_sub(1);
                let remaining = self.scale - fraction;
                for remainder in 0..self.modulus {
                    governor.check()?;
                    let accepting = state.accepting
                        && (size(remainder) * size(padding[remaining]))
                            .is_multiple_of(size(self.modulus));
                    let mut edges = Vec::new();
                    edges
                        .try_reserve_exact(12)
                        .map_err(|error| allocation_error(&error))?;
                    for &(first, last, next) in &state.edges {
                        for byte in *b"-.0123456789" {
                            let character = char::from(byte);
                            if (first..=last).contains(&character)
                                && let Some((phase, remainder)) =
                                    self.transition(phase, remainder, byte)
                            {
                                edges.push((character, character, index(next, phase, remainder)));
                            }
                        }
                    }
                    rows.push((accepting, edges));
                }
            }
        }
        regex::minimal(
            &rows
                .iter()
                .map(|(accepting, edges)| (*accepting, edges.iter().copied())),
            governor,
        )
        .map_err(interval_failure)
    }

    fn advance(&self, remainder: usize, digit: u8) -> usize {
        // The modulus fits u32, so every transition product fits u64.
        usize::try_from((size(remainder) * 10 + u64::from(digit)) % size(self.modulus))
            .expect("the remainder fits the admitted modulus")
    }

    fn transition(&self, phase: usize, remainder: usize, byte: u8) -> Option<(usize, usize)> {
        match byte {
            b'-' if phase == 0 => Some((phase, remainder)),
            b'.' if phase == 0 && !self.integer => Some((1, remainder)),
            b'0'..=b'9' if phase == 0 => Some((phase, self.advance(remainder, byte - b'0'))),
            b'0'..=b'9' if phase <= self.scale => {
                Some((phase + 1, self.advance(remainder, byte - b'0')))
            }
            b'0' if phase > self.scale => Some((phase, remainder)),
            _ => None,
        }
    }
}

fn read_modulus(mut digits: impl Iterator<Item = u8>) -> Result<u32, Error> {
    digits
        .try_fold(0_u32, |coefficient, digit| {
            coefficient.checked_mul(10)?.checked_add(u32::from(digit))
        })
        .ok_or(Error::RuleSpace)
}

fn integer_modulus(
    digits: impl Iterator<Item = u8>,
    scale: u64,
    governor: &mut Governor,
) -> Result<u32, Error> {
    let mut coefficient = ScratchVec::new(governor);
    coefficient.extend(digits)?;
    let mut digits = coefficient.as_mut_slice();
    // The last significant digit is nonzero. At most one of the two
    // factors can divide the coefficient, so each pass uses the same factor.
    let factor = match digits.last() {
        Some(5) => 5,
        Some(2 | 4 | 6 | 8) => 2,
        _ => return read_modulus(digits.iter().copied()),
    };
    for _ in 0..scale {
        if !digits
            .last()
            .is_some_and(|digit| digit.is_multiple_of(factor))
        {
            break;
        }
        governor.charge(Resource::Work, size(digits.len()))?;
        let mut remainder = 0;
        for digit in &mut *digits {
            let numerator = remainder * 10 + *digit;
            *digit = numerator / factor;
            remainder = numerator % factor;
        }
        if digits.first() == Some(&0) {
            digits = &mut digits[1..];
        }
    }
    governor.charge(Resource::Work, size(digits.len()))?;
    read_modulus(digits.iter().copied())
}

/// Translate only the internal digit-expression alphabet. Decimal bounds
/// remain the existing emitter's language and are never rounded or rebuilt.
fn interval_pattern(interval: &str, governor: &mut Governor) -> Result<ScratchString, Error> {
    governor.charge(Resource::Work, size(interval.len()).saturating_add(2))?;
    let mut pattern = ScratchString::new(governor);
    pattern.push_str("^(?:")?;
    for byte in interval.bytes() {
        match byte {
            b' ' | b'"' => {}
            b'.' => pattern.push_str(r"\.")?,
            b'0'..=b'9' | b'-' | b'[' | b']' | b'(' | b')' | b'?' | b'*' | b'+' | b'|' => {
                pattern.push(char::from(byte))?;
            }
            _ => return Err(Error::Interval),
        }
    }
    pattern.push_str(")$")?;
    Ok(pattern)
}

fn interval_failure(reason: Failure) -> Error {
    match reason {
        Failure::Empty => Error::Empty,
        Failure::Resource(reason) => Error::Resource(reason),
        _ => Error::Interval,
    }
}

fn allocation_error(error: &std::collections::TryReserveError) -> Error {
    Error::Resource(StopReason::InvalidInput(format!(
        "scratch allocation failed: {error}"
    )))
}
