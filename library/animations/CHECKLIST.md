# Creature animation checklist

Use this checklist to plan a playable motion deck for a completed rig. Base coverage is **22 entries per body plan across 15 body plans**, or **330 frame sheets**, with targeted studies added where a transition or maneuver needs a closer look. A creature's locomotion and available anatomy determine the individual actions.

## Coverage per body plan

| Category | Target | Motion to cover |
| --- | ---: | --- |
| `locomotion` | 5 | Slow and fast travel, a characteristic alternate gait, and both turning directions. |
| `transition` | 4 | Start, stop, departure from a support surface or medium, and return to it. |
| `idle` | 4 | Neutral idle, alert idle, rest or sleep, and a small maintenance motion such as grooming, a shake, a balance correction, or a breath. |
| `feeding` | 3 | Orient toward the target, take food using the appropriate mouth or appendage, and process food or recover to idle. |
| `combat` | 3 | Readable threat display, an anatomy-appropriate game action such as a bite or swat, and an evasive or defensive action. |
| `reaction` | 3 | Startle or flinch, a loss-of-balance or defeat pose, and a recovery or reset. |

Game animation packages commonly separate continuous movement from starts, stops, turns, takeoff, and landing so gameplay can drive the transitions. Finite interactions can play over a state machine or as whole-body clips. The allocation above adapts those examples to different creature bodies. The target counts can vary within a deck where a body plan needs different actions. [Epic's Lyra animation breakdown](https://dev.epicgames.com/documentation/unreal-engine/animation-in-lyra-sample-game-in-unreal-engine) · [Unreal Engine state machines](https://dev.epicgames.com/documentation/unreal-engine/state-machines-in-unreal-engine) · [Godot AnimationTree](https://docs.godotengine.org/en/stable/tutorials/animation/animation_tree.html)

## Anatomy-specific alternatives

| Body plan | Characteristic travel and transitions | Contacts and action substitutions |
| --- | --- | --- |
| Biped | Walk, run, sidestep, pivot, jump, land | Two foot plants, counter-swing, hand reach, braced reaction |
| Hoofed quadruped | Walk, trot, gallop, start, brake | Distinct fore and hind footfalls, collected and extended bounds, graze, head toss |
| Pawed quadruped | Stalk, walk, trot, bound, pounce | Paw placements and spine flexion, nose search, paw swipe, settle |
| Hopper | Small hops, travel bounds, jump turn, cushioned landing | Hind-foot load and launch, flight, forefoot or tail assist where present |
| Hexapod | Alternating tripod walk, faster stepping, pivot, step over | Leg-group timing, support transfer, antenna scan, grooming |
| Bird | Takeoff, flap, glide, bank, flare, land | Wing beats, foot release and touch, perch balance, peck or preen |
| Bat | Drop or launch, flap, bank, brake, land or hang | Membrane flex, foot release and grip, head scan, fold wings |
| Flying insect | Hover, dart, translate, turn, land | Wing-driven lift with body attitude changes, tarsal contact, proboscis or antenna use |
| Glider | Launch, glide, bank, stall recovery, settle | Surface spread, tuck and flare, landing contact, mantle or wing fold |
| Climber | Ascend, descend, traverse, transfer, detach and land | Individually placed grips, planted support contacts, reach and regrip |
| Fish | Cruise, burst, bank, brake, depth change | Head-to-tail bend propagation, tail stroke, fin trim, mouth opening |
| Cetacean | Cruise, sprint, dive, surface, breach or settle | Vertical fluke beat, flipper trim, roll, surface breath |
| Paddler | Stroke, glide, reverse, turn, surface transition | Stroke and recovery phases, left/right propulsion, float idle, food gather |
| Serpentine | Lateral undulation, crawl, turn, coil, uncoil | Moving axial waves and substrate contact, head-led reach, withdrawal |
| Radial | Pulse, drift, steer, contract and expand, attach or release | Ring or arm phasing, contact at tips, local withdrawal, prey draw-in |

Choose alternatives from the rig's anatomy. A frame sheet can retain the intent of a movement even where the contact pattern changes. For example, a terrestrial stop can become an aerial flare or an aquatic brake. The *Spore* team described motion using morphology-independent structure and style, then derived pose goals for a specific character. Quadruped production talks also document blending authored gaits and adapting placements to terrain. [Hecker et al., SIGGRAPH 2008](https://chrishecker.com/Real-time_Motion_Retargeting_to_Highly_Varied_User-Created_Morphologies) · [The Molasses Flood's quadruped animation talk](https://www.gdcvault.com/play/1023209/Animating-Quadruped-Characters-in-The) · [Ubisoft's wildlife grounding talk](https://www.gdcvault.com/play/1022027/Grounding-Wildlife-in-the-Mountains)

## Current coverage

Counts include the targeted studies. The base category targets guide coverage.
Ground decks contain extra gait and stance variations, with gaps in transitions
and feeding. Air decks concentrate on launch, landing and flight control, with
some reaction and grip transitions still open. The fish deck adds burst,
braking and turning studies above the base targets. The remaining water and
serpentine decks meet the category targets.

| Body plan | Travel | Transitions | Idle | Feeding | Combat | Reactions | Next studies |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Biped | 8 | 2 | 4 | 2 | 3 | 3 | Planted turn, start from idle, stop, food handling |
| Hoofed quadruped | 9 | 7 | 4 | 2 | 3 | 3 | Food handling and chewing |
| Pawed quadruped | 8 | 2 | 4 | 2 | 3 | 3 | Planted turn, start from idle, stop, food handling |
| Hopper | 8 | 2 | 4 | 2 | 3 | 3 | Launch and landing transitions, food handling |
| Hexapod | 8 | 2 | 4 | 2 | 3 | 3 | Tripod gait starts and stops, food handling |
| Bird | 8 | 6 | 4 | 3 | 3 | 2 | Additional recoil or interrupted-flight recovery |
| Bat | 6 | 3 | 4 | 3 | 3 | 3 | From free flight to overhead grip |
| Flying insect | 8 | 4 | 4 | 3 | 3 | 2 | Additional evasive recovery |
| Glider | 6 | 3 | 4 | 3 | 3 | 3 | Recover from a glide stall |
| Climber | 6 | 3 | 4 | 3 | 3 | 3 | Grip transfer between surfaces |
| Fish | 7 | 7 | 4 | 3 | 3 | 4 | Category targets met |
| Cetacean | 5 | 4 | 4 | 3 | 3 | 3 | Category targets met |
| Paddler | 5 | 4 | 4 | 3 | 3 | 3 | Category targets met |
| Serpentine | 5 | 4 | 4 | 3 | 3 | 3 | Category targets met |
| Radial | 5 | 4 | 4 | 3 | 3 | 3 | Category targets met |

## Open runtime gaps

| Study | Current status | Work before binding |
| --- | --- | --- |
| Hoofed gallop | The catalog reports `unavailable` until the runtime advertises `hoofed_gallop`. | Implement the staggered gait, report support only on appropriate rigs, and verify contacts and skin through a full stride. |
| Biped obstacle step | The sheet is available for reference. | Implement an obstacle step with a planted support foot, verify clearance, then set `native_clip`. |

## Later sheet refinements

- Distinguish the canter's three beats and suspension from the gallop.
- Add asymmetrical recoveries to the remaining displays and a traveling body wave to fish cruise.
- Add nonuniform key timing and review flipper visibility on paddler strokes.

## Review a frame sheet

- Read the entire move in silhouette. Label enough chronological keys to see anticipation, contact, load, release, and recovery where they apply. For a cycle, check the last key against the first. For a one-shot, check the starting and ending pose.
- Name support feet or grips, propulsion surfaces, and task contacts. For running, record the order and spacing of touchdowns as well as any aerial interval. For swimming and flight, identify the power stroke, recovery, and what part stabilizes the body.
- Mark the camera direction and the anatomical side of visible limbs. Give a [0, 1] normalized phase to each key. Separate body travel from bob or rotation, and mark whether export uses in-place or root motion.
- Check the sheet against the body plan and general motion principles: support order, stroke phase, and how weight moves through the body. Identify occluded joints and inferred contacts in review notes.
- After binding, preview the baked motion on a matching rig. Inspect planted-contact drift, unreachable pose goals, excessive joint turns, stretched triangles, and unintended intersections. A compatible reference sheet and a verified baked clip have separate checks. [Epic's stride and distance matching example](https://dev.epicgames.com/documentation/unreal-engine/animation-in-lyra-sample-game-in-unreal-engine)

## Keep the library original

The project holds no media licenses. Author every study from the body plan and general motion principles, and draw it with the pose generator. Do not commit third-party footage, frames, traced outlines, quotations, or links to source clips, and do not name a clip, creator, or timecode in a deck. The catalog loader rejects any entry with a `source` field. Write motion notes in your own words. A note should describe what the body does, not what a particular recording shows.
