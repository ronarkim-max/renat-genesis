//! A patch route evaluates real bipolar performance signals in the audio path.
pub(crate) fn modulation(source: usize, target: usize, amount: f32, signals: [f32; 4]) -> [f32; 4] {
    let mut offsets = [0.0; 4];
    if let (Some(signal), Some(destination)) = (signals.get(source), offsets.get_mut(target)) {
        if amount.is_finite() && signal.is_finite() {
            *destination = signal.clamp(-1.0, 1.0) * (2.0 * amount.clamp(0.0, 1.0) - 1.0);
        }
    }
    offsets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_is_sparse_and_bipolar() {
        let signals = [0.25, 0.5, -0.75, 1.0];
        assert_eq!(modulation(2, 1, 0.0, signals), [0.0, 0.75, 0.0, 0.0]);
        assert_eq!(modulation(3, 2, 0.5, signals), [0.0; 4]);
        assert_eq!(modulation(4, 2, 1.0, signals), [0.0; 4]);
    }
}

#[derive(Clone,Copy,serde::Deserialize,serde::Serialize)]
#[serde(rename_all="snake_case")]
pub enum Source { Motion,Velocity,Envelope,Ecosystem }
#[derive(Clone,Copy,serde::Deserialize,serde::Serialize)]
#[serde(rename_all="snake_case")]
pub enum Destination { Colour,Coupling,Cutoff,Pan }

#[derive(Clone,Copy,serde::Deserialize,serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Route { pub source:Source, pub target:Destination, pub depth:f32, pub curve:f32, pub smoothing_ms:f32 }

pub(crate) struct Matrix(Vec<(Route,f32,f32)>);
impl Matrix {
    pub fn prepare(routes:&[Route],rate:u32)->Option<Self>{
        if routes.len()>16{return None;}
        let mut rows=Vec::with_capacity(routes.len());
        for &r in routes {
            if !(-1.0..=1.).contains(&r.depth)||!(0.25..=4.).contains(&r.curve)||!(0.0..=2000.).contains(&r.smoothing_ms){return None;}
            let alpha=if r.smoothing_ms==0.{1.}else{-(-32000./(rate as f32*r.smoothing_ms)).exp_m1()};
            rows.push((r,alpha,0.));
        }
        Some(Self(rows))
    }
    pub fn reset(&mut self){for (_,_,y) in &mut self.0 {*y=0.;}}
    pub fn tick(&mut self,signals:[f32;4], mut sums:[f32;4])->[f32;4]{
        for (r,alpha,y) in &mut self.0{
            let x=signals[r.source as usize].clamp(-1.,1.);
            *y+=*alpha*(r.depth*x.signum()*x.abs().powf(r.curve)-*y);
            sums[r.target as usize]+=*y;
        }
        sums.map(|x|x.clamp(-1.,1.))
    }
}

#[cfg(test)]
mod polyroute_tests {
    use super::*;
    #[test]
    fn independent_buses_add_before_clamping_and_smooth_on_reset() {
        let row=Route {source:Source::Motion,target:Destination::Cutoff,depth:1.,curve:1.,smoothing_ms:0.};
        let second=Route{source:Source::Velocity,depth:-0.5,..row};
        let third=Route{target:Destination::Pan,curve:2.,..row};
        let mut matrix=Matrix::prepare(&[row,second,third],48000).unwrap();
        assert_eq!(matrix.tick([0.5,0.5,0.,0.],[0.;4]),[0.,0.,0.25,0.25]);
        let mut slow=Matrix::prepare(&[Route{smoothing_ms:200.,..row}],48000).unwrap();
        let one=slow.tick([1.;4],[0.;4])[2]; let two=slow.tick([1.;4],[0.;4])[2];
        assert!(0.<one && one<two && two<1.);
        slow.reset(); assert_eq!(slow.tick([1.;4],[0.;4])[2],one);
        assert!(Matrix::prepare(&[row;17],48000).is_none());
    }
}
