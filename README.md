<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="doc/images/readme/header-dark.png">
    <img src="doc/images/readme/header-light.png" width="520" alt="Grizzco Lab: Salmon Run, recorded to the millisecond and studied frame by frame">
  </picture>
</p>

<p align="center">
  A home lab for Splatoon 3's Salmon Run: it records every press of the Pro
  Controller beside the console's picture and sound, lets you study each frame,
  and hands the controller to models and a hand-written bot.
</p>

<p align="center">
  <b><a href="https://agentzero.ink/">Watch it play, live: agentzero.ink</a></b><br>
  AgentZero, the policy learning Salmon Run in this lab, with its map, its
  controller, its score and its last ten games.
</p>

<p align="center">
  <a href="https://article.cjr.host/grizzco-lab/">Homepage</a> ·
  <a href="https://article.cjr.host/grizzco-lab/notes.html">Field notes</a> ·
  <a href="https://article.cjr.host/grizzco-lab/story.html">Story</a> ·
  <a href="https://apps.cjr.host/grizzco-lab/download/idm/">IDM download</a> ·
  <a href="doc/manual.md">Manual</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

<p>
<img src="doc/images/studio-salmon.webp" width="100%" alt="The Studio: a wave of Salmon Run playing live with the controller's sticks, buttons and turns drawn over it, a 3D Pro Controller, the recording clock and the Techniques panel open on Salmon Run's weapons">
</p>

A Raspberry Pi sits between the Pro Controller and the Switch, so the console
sees an ordinary wired controller while every report is stamped and streamed
to a Linux PC with a capture card. The PC runs Grizzco Lab: one page, open in
any browser on your network, with seven apps.

## Studio

Play as usual and every press is kept. The live picture comes with your
sticks, buttons and turn rates drawn over it and a 3D Pro Controller that
tilts with the gyro; Record writes the controller, the video with its sound
and the game's sensitivities into one session folder, lined up to the
millisecond. A key marks a technique, a weapon or a special while you play,
and the Replay panel sends recorded actions back to the Switch. With a
software console in place of the Switch, the Studio also starts it, opens
its picture in a window and sets up each job.

<p align="center"><img src="doc/images/studio-console.webp" width="560" alt="The Studio's console controls and its Job setup panel: stage, weapon, seed, tides and hazard"></p>

## Inkspector

Check every frame of a recording: the controller's labels drawn over the
picture after the game's own delay, a model's predictions against the truth
with every mismatch edged in red, and a Label mode that boxes Salmonids, eggs
and baskets, with SAM 2.1 to follow a box through the frames.

<img src="doc/images/inkspector-label.webp" width="100%" alt="The Inkspector in Label mode, with boxes around Salmonids on a recorded frame">

## Cuttlefish

An AI coach for Salmon Run that shows its work. Ask about your play, a moment
or a stretch of a video, and it looks things up, cites what it used and says
what the answer cost; before it answers about a video it writes down what it
sees, which you can correct. It also keeps video reviews with comments and
drawings, translates the jargon between English, Japanese and Chinese, and
keeps the Overfishing Pedia, every term with its official names in three
languages and the game data's fact cards.

<img src="doc/images/cuttlefish-chat.webp" width="100%" alt="Cuttlefish answering how many Splattershot shots pop a Steelhead's bomb, with its sources, what it looked up and the answer's cost">

## Vision

Detect and track Salmonids through a recording with our own Salmon Run
detector (good on big Salmonids, weak on small ones) or COCO's YOLOv8, and
send the boxes to the Inkspector to be checked.

<img src="doc/images/vision.webp" width="100%" alt="Vision: the Salmon Run detector's boxes on a golden egg, a Cohock and a Stinger, beside the detector's card">

## Predictor

See what the inverse dynamics model (IDM) reads off any video, a recording, a
file or a YouTube range, against the truth, with F1 and correlation for every
button and axis. Online, a policy plays a video or the Switch itself, held to
human press rates, and the moment you touch the controller it is yours.

<img src="doc/images/predictor.webp" width="100%" alt="The Predictor: predicted keys and sticks against the truth on a held-out recording">

## Pipeline

Both GPUs and the experiment queue, live: what runs on each with its progress
and loss curves, what waits in the order you drag it into, what came out, and
how much disk is left.

<img src="doc/images/pipeline.webp" width="100%" alt="The Pipeline on a demo queue: two machines side by side, each with a running experiment and its loss curve">

## Catalog

Pages of your own beside the other apps: put HTML files and a README in one
folder, such as a searchable list of videos made by a script, and each is a
tab here, in the lab's light or dark theme.

## What we learned

The [field notes](https://article.cjr.host/grizzco-lab/notes.html) go
through two months of approaches and what we measured in each:

- The IDM reads the controller off the picture: on three jobs it never saw,
  the camera's turn at r 0.84 and swimming at frame F1 0.92. It learned from
  1.49 hours of our own recordings, and it is
  [free to download](https://apps.cjr.host/grizzco-lab/download/idm/).
- No policy we trained by November had learned to play. Imitation of top
  players' video copied the picture's motion instead of deciding, and policies
  trained by reinforcement learning on the real game banked no egg of their own
  in 2,165 jobs.
- In December AgentZero began to learn in an offline model of the job, from the
  game's state instead of the picture. It has since cleared wave 1 in nine jobs
  of ten at the lowest hazard, and once at hazard 100%. It practises in public
  at [agentzero.ink](https://agentzero.ink/).
- A hand-written bot clears wave 1 in about nine jobs of ten at the lowest
  hazard, and in none of 6,661 at hazard 100%.

[Shift Log](https://article.cjr.host/grizzco-lab/story.html) tells how it
began, up to the end of September, as a story in English and Chinese.

## Run your own

There is no installer: you build the lab on a Linux PC with a capture card
(ffmpeg, PulseAudio, an NVIDIA GPU for the default encoders) and the proxy for
a Raspberry Pi 4, then open the page in a browser at home. It has no login, so
keep it on your own network; Cuttlefish answers with your own Anthropic API
key. [CONTRIBUTING.md](CONTRIBUTING.md#run-your-own-lab) has the requirements,
the quick start and every setting, and [the manual](doc/manual.md) has every
panel.

## Credits

Grizzco Lab is a personal project, not affiliated with Nintendo; Splatoon and
Salmon Run are Nintendo's. Weapon and special names and pictures and the game
data's fact cards come from [Lean's Splatoon 3 datamine](https://leanny.github.io/).
