use genesis_instrument::{bank::factory_patch,feature_routes::{Feature,FeatureRoute},Instrument};
use genesis_core::dsp::Midi;

#[test]
fn shared_score_feature_ab_and_recall() {
    for feature in [Feature::Brightness,Feature::Transient,Feature::Resource] {
        let mut patch=factory_patch(5).unwrap();
        let render=|p|{
            let mut engine=Instrument::from_patch(24000,p).unwrap();
            engine.set_parameter(1,0.);
            let mut samples=Vec::new();
            for i in 0..18_000 {
                match i { 0|8000=>engine.midi(Midi::NoteOn{note:60,velocity:110}),
                          6000|13000=>engine.midi(Midi::NoteOff{note:60}), _=>{} }
                samples.push(engine.frame()[0]);
            }
            samples
        };
        let baseline=render(patch.clone());
        patch.feature_routes.push(FeatureRoute{from:1,to:0,feature,depth:0.85,response_ms:8.});
        let live=render(patch.clone());
        assert_eq!(live,render(serde_json::from_slice(&serde_json::to_vec(&patch).unwrap()).unwrap()));
        let difference=baseline.iter().zip(live).map(|(a,b)|(a-b).powi(2)).sum::<f32>();
        assert!(difference>1e-8,"inaudible feature path: {difference}");
    }
}
