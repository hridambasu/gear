use std::sync::{Arc, Mutex};
use std::thread;
use std::fmt::Debug;

const threshold:usize = 100; // Threshold set to 100

pub fn from_elem<T: Clone + Default>(elem: T, n: usize) -> Vec<T> {
    vec![elem; n]
}

// Function to split work between threads based on a threshold
fn split_work<T, R>(input: Vec<T>, f: fn(T) -> R) -> Vec<R> 
where
    T: Send + Sync + Clone + 'static,
    R: Send + 'static + Debug + Default + Clone,
{
    let len = input.len();

    // If input length is shorter than threshold, no splitting occurs
    if len <= threshold {
        input.into_iter().map(f).collect()
    } else {
        // Split work between threads
        let chunk_size = len / num_cpus::get(); // Divide work equally among available CPUs
        let results = from_elem(Default::default(), len); // Initialize with default value
        let arc_results = Arc::new(Mutex::new(results.clone())); // Clone input for each thread
        let mut handles = vec![];

        for (index, chunk) in input.chunks(chunk_size).enumerate() {
            let chunk_arc = Arc::clone(&arc_results);
            let chunk = chunk.to_owned(); // Clone the chunk for each thread
            let handle = thread::spawn(move || {
                let mut chunk_results = vec![];
                for item in chunk {
                    chunk_results.push(f(item));
                }
                let mut locked_results = chunk_arc.lock().unwrap();
                let start_index = index * chunk_size;
                for (idx, result) in chunk_results.into_iter().enumerate() {
                    locked_results[start_index + idx] = result;
                }
            });
            handles.push(handle);
        }

        for handle in handles {
            handle.join().unwrap();
        }

        // Extract results from Arc<Mutex<_>>
        let locked_results = Arc::try_unwrap(arc_results).unwrap().into_inner().unwrap();
        locked_results.clone()
    }
}

// Example usage
fn main() {
    let data: Vec<i64> = (1..1000001).collect();

    // Example function to compute square
    let square = |x: i64| x * x;

    let results = split_work(data, square); 
    println!("{:?}", results);
}
