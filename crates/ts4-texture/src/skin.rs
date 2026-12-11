//! TS4SimRipper SkinBlender.cs, PeltBlender.cs and the sculpt stack in Form1.cs.
use crate::{
    Result,
    device::{Canvas, Op, Params},
    pelt,
    sources::Sources,
};
use anyhow::Context;
use ts4_cas::{Sculpt, Tone};
use ts4_sim::SimDescription;
use ts4_types::{Age, AgeGender, Gender, ResourceKey, Species, rtype};
use wgpu::Texture;

const WOLF_DETAILS: [u64; 5] = [
    0x1F52549DEC59E9DA,
    0x59A47D8E3E13DEF2,
    0x342ADDA798142502,
    0x7DBF069EF4CC602F,
    0xD26D60979C93ABD1,
];

fn detail_index(age: Age, gender: Gender) -> usize {
    let i = match age {
        Age::Baby => 0,
        Age::Toddler | Age::Infant => 1,
        Age::Child => 2,
        Age::Teen => 3,
        Age::YoungAdult => 4,
        Age::Adult => 5,
        Age::Elder => 6,
    };
    if i >= 3 && gender == Gender::Female {
        i + 8
    } else {
        i
    }
}

fn sculpt_order(s: &Sculpt) -> u8 {
    match s.region {
        3 => 1,
        6 => 2,
        5 => 3,
        4 => 4,
        2 => 5,
        1 => 6,
        0 => 7,
        _ => 8,
    }
}

// A swatch's HSL overlay colour is constant across the entire atlas.
fn hue_colour(hue: u16) -> [f32; 4] {
    let l = 127. / 240.;
    let s = 127. / 240.;
    let high = l + s - l * s;
    let low = 2. * l - high;
    let channel = |delta: f32| {
        let h = (hue as f32 / 239. + delta).rem_euclid(1.);
        let t = if h * 6. < 1. {
            h * 6.
        } else if h * 2. < 1. {
            1.
        } else if h * 3. < 2. {
            (0.666 - h) * 6.
        } else {
            0.
        };
        ((low + (high - low) * t) * 255.).round().clamp(0., 255.) / 255.
    };
    [channel(0.333), channel(0.), channel(-0.333), 1.]
}

fn overlay_for(overlays: &[(AgeGender, u64)], sim: &SimDescription) -> Option<u64> {
    let ag = sim.age.flag() | sim.gender.flag();
    overlays
        .iter()
        .filter(|(f, id)| {
            *id != 0
                && (f.age().0 == 0 || f.age().intersects(ag.age()))
                && (f.gender().0 == 0 || f.gender().intersects(ag.gender()))
        })
        .min_by_key(|(f, _)| {
            if *f == ag {
                0
            } else if f.0 == 0 {
                32
            } else {
                f.0.count_ones() + 1
            }
        })
        .map(|(_, id)| *id)
}

impl Sources<'_> {
    fn draw_instance(&self, dst: &mut Canvas, id: u64, opacity: f32) -> Result<()> {
        if opacity > 0.
            && let Some(t) = self.instance(id)?
        {
            self.painter.draw(dst, &t, None, Params::layer(0, opacity));
        }
        Ok(())
    }

    fn sculpts(&self, sim: &SimDescription, dst: &mut Canvas) -> Result<()> {
        let mut sculpts = Vec::new();
        for id in &sim.sculpts {
            if let Some(bytes) = self.index.get_instance(rtype::SCULPT, *id)? {
                sculpts.push(Sculpt::parse(&bytes).with_context(|| format!("sculpt {id:016X}"))?);
            }
        }
        sculpts.sort_by_key(sculpt_order);
        for s in sculpts {
            if let Some(t) = self.diffuse(s.texture)? {
                self.painter.draw(dst, &t, None, Params::new(Op::Over));
            }
        }
        Ok(())
    }

    pub fn skin(
        &self,
        sim: &SimDescription,
        tone: Option<&Tone>,
        size: (u32, u32),
        shading: &[Option<ResourceKey>],
    ) -> Result<Canvas> {
        let paint = self.painter;
        let mut details = paint.canvas(size);
        let i = detail_index(sim.age, sim.gender);
        let Some(neutral) = self.instance(DETAILS[i][0])? else {
            // GetCurrentModel uses LightGray when DisplayableSkintone cannot
            // obtain an age's base detail. Keep the accessory strip clear.
            let gray = paint
                .gpu
                .upload_rgba("missing skin detail", 1, 1, &[211, 211, 211, 255]);
            paint.draw(&mut details, &gray, None, Params::new(Op::CropSkin));
            return Ok(details);
        };
        self.sculpts(sim, &mut details)?;
        paint.draw(&mut details, &neutral, None, Params::new(Op::Over));
        let overlays = (i >= 3).then(|| &DETAILS[i + 4]);
        if let Some(row) = overlays {
            self.draw_instance(&mut details, row[0], 1.)?;
        }
        for (n, &weight) in sim.physique[..4].iter().enumerate() {
            self.draw_instance(&mut details, DETAILS[i][n + 1], weight)?;
            if let Some(row) = overlays {
                self.draw_instance(&mut details, row[n + 1], weight)?;
            }
        }
        for key in shading {
            if let Some(t) = self.diffuse(*key)? {
                paint.draw(&mut details, &t, None, Params::new(Op::Over));
            }
        }
        if let Some(tone) = tone
            && let Some(set) = tone.skin_sets.first()
            && let Some(skin) = self.instance(set.texture)?
        {
            let mut p = Params::new(Op::Skin);
            // SkinBlender divides two integers for the saturation factor.
            p.factors = [
                1.,
                sim.skin_tone_shift,
                tone.opacity as f32 / 100.,
                (tone.saturation / 100) as f32,
            ];
            p.color = hue_colour(tone.hue);
            paint.draw(&mut details, &skin, None, p);
            if let Some(overlay) =
                overlay_for(&set.overlays, sim).or_else(|| overlay_for(&tone.overlays, sim))
            {
                self.draw_instance(&mut details, overlay, 1.)?;
            }
            let mouth = paint.upload(include_bytes!("../data/HeadMouthColor.png"))?;
            paint.draw(&mut details, &mouth, None, Params::new(Op::Over));
        }
        let mut skin = paint.canvas(size);
        paint.draw(&mut skin, &details.image, None, Params::new(Op::CropSkin));
        Ok(skin)
    }

    pub fn fur(
        &self,
        sim: &SimDescription,
        size: (u32, u32),
        wing: Option<&Texture>,
    ) -> Result<Canvas> {
        let mut detail = self.painter.canvas(size);
        let bundled: &[u8] = match sim.species {
            Species::Human if wing.is_some() => include_bytes!("../data/FairySkin.png"),
            Species::Human => include_bytes!("../data/WerewolfSkin.png"),
            Species::Cat => include_bytes!("../data/CatSkin.png"),
            Species::Horse => include_bytes!("../data/HorseSkin.png"),
            Species::Dog | Species::LittleDog | Species::Fox => {
                include_bytes!("../data/DogSkin.png")
            }
        };
        self.painter.draw(
            &mut detail,
            &self.painter.upload(bundled)?,
            None,
            Params::new(Op::Over),
        );
        if let Some(wing) = wing {
            self.painter
                .draw(&mut detail, wing, None, Params::new(Op::Over));
        } else {
            if sim.species == Species::Human {
                for (id, weight) in WOLF_DETAILS
                    .into_iter()
                    .zip(std::iter::once(1.).chain(sim.physique[..4].iter().copied()))
                {
                    self.draw_instance(&mut detail, id, weight)?;
                }
            }
            self.sculpts(sim, &mut detail)?;
        }
        let mut coat = self.painter.canvas(size);
        let mut painted = false;
        for &(id, argb) in &sim.pelt_layers {
            let Some(bytes) = self.index.get_instance(rtype::PELT_LAYER, id)? else {
                continue;
            };
            let mask =
                pelt::mask_instance(&bytes).with_context(|| format!("pelt layer {id:016X}"))?;
            if let Some(t) = self.instance(mask)? {
                let [_, r, g, b] = argb.to_be_bytes();
                let mut p = Params::new(Op::Tint);
                p.color = [r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.];
                self.painter.draw(&mut coat, &t, None, p);
                painted = true;
            }
        }
        if !painted {
            return Ok(detail);
        }
        self.painter
            .draw(&mut coat, &detail.image, None, Params::new(Op::Fur));
        Ok(coat)
    }
}

const DETAILS: [[u64; 5]; 19] = [
    [0x0A11C0657FBDB54F, 0, 0, 0, 0], // baby
    [
        0xD19E353A4001EC4D,
        0xCB74D8715AACAEE5,
        0,
        0xFFECB88D957AB9C8,
        0,
    ], // toddler
    [
        0x9CB2C5C93E357C62,
        0xD35E44A00EC82DD2,
        0,
        0xDCE1DE32790EEE2D,
        0,
    ], // child
    [
        0x48F11375333EDB51,
        0xC5A686CB8DEAD669,
        0x050DA429AF8F8579,
        0x5B5168D56FB549CC,
        0x493919D5653D6D22,
    ], // teen male
    [
        0x58F8275474E1AE00,
        0x8225CF86E9ADE5A8,
        0xF5A23C00099ADF1C,
        0xA6DF5710210EC357,
        0x1E40BE1064236B31,
    ], // YA male
    [
        0x308855B3BFF0E848,
        0x0D2BCAD6902710D0,
        0x14F31CC55B6B8D94,
        0x37EF8E5A749B458F,
        0x2930155A6CFBC099,
    ], // adult male
    [
        0x24DFF8E30DC7E5DC,
        0xF949199CADA33974,
        0xA64804A650DC3CB8,
        0x120B1D9B35364743,
        0x47F4E49B544D0695,
    ], // elder male
    [
        0xA062AF087257C3AA,
        0x614DF350B2288202,
        0x9B76618343015672,
        0xA30CC4B09CB5AA9F,
        0x15CCD44E2A798561,
    ], // teen male overlay
    [
        0xA3EC609A2DAB31D3,
        0xE6997ACD10E7ADFB,
        0x8A4EC419617EFB8F,
        0x983C2A528E708C94,
        0x4C97A925081CFE8A,
    ], // YA male overlay
    [
        0x265B16FA4E7DA19B,
        0x25549E2A0EA2EA03,
        0x049310925E1F7507,
        0xBE003BD8D1E4F6CC,
        0x0FF4F3A205CF3792,
    ], // adult male overlay
    [
        0x25EBBD9BED791D4F,
        0x15B4CE7F555B78E7,
        0x02749727C1E4936B,
        0x0DDA0E70371F1850,
        0xE4DC67D79FE3259E,
    ], // elder male overlay
    [
        0x737A5FF0EB729888,
        0xCB60F0F987055510,
        0xD9BEAB29970846D4,
        0x3A8BC2ABBFEA0DCF,
        0x286649ABB5675FD9,
    ], // teen female
    [
        0x36C865290B1F4E79,
        0x5A0156E11FEB7ED1,
        0x980C64FFD5139131,
        0x1A2B3CB6DF532C84,
        0x95006DB72556DFEA,
    ], // YA female
    [
        0x59093C1074E2C911,
        0xB45360AD81F01829,
        0x404315C573F47F39,
        0x58B534842466818C,
        0x469DE58419F058E2,
    ], // adult female
    [
        0x2356ABE32AC4C255,
        0xF6F5AF6EB76D95CD,
        0xD197EDA66965137D,
        0x33AAC3C4E5BB2680,
        0x65CEB4C5019CBDFE,
    ], // elder female
    [
        0xF85FB112905485DB,
        0x983E38E671724943,
        0x87C948F0D0911447,
        0x24C0445548F4DD0C,
        0x769AFB69C35341D2,
    ], // teen female overlay
    [
        0x0A136CA1147B1772,
        0xDA72BC0116BD2B2A,
        0xE2C41710B0F9748A,
        0x084BCF43E871B757,
        0xB356C29F445C7C69,
    ], // YA female overlay
    [
        0x53F13B3669333A6A,
        0x6B5D4119F5F3E3C2,
        0x6E20B376A7440832,
        0x38E5BC3422C0E85F,
        0x4C23AB3892B08421,
    ], // adult female overlay
    [
        0x1E1930AE6138725E,
        0xDFD33956DE308196,
        0xDA922B3518C2D1E6,
        0x718F473471CA0653,
        0x2433EE3BE4F044AD,
    ], // elder female overlay
];
