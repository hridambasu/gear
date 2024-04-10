This repo contains a user-friendly library with one basic function to split some generic computational work between threads. Split occurs only on some threshold - if computational work (input length) is shorter than this threshold, no splitting occurs and no threads are created. </br>
In this repo, the computational task is squaring a vector of numbers. </br>

In order to run the code: </br>

First git clone the repo. </br>
Type `Cargo run` in order to run the file containing the multi-threading example.
