# The reasons

:::lead

Why another language? Because I was fed up with null reference errors at runtime, and because I did not find the balance that I was looking for.

:::

## Errors belong to compile time

It began with null references. The program compiles, it runs, and one day there is nothing where an object should be. The compiler could have said so before.

In PPL a type that can be empty says so, and the compiler makes you look before you use the value. The same idea goes through the whole language. We tried to reach as much reliability as we could, and that means catching errors while the program is compiled, as far as possible, and not while it runs.

## I looked at Rust

It is nice, and it is not nice. Its syntax is sometimes very cryptic. Single ownership is good, but as a rule for everything it is too much of a restriction.

I think that single ownership should be a matter of optimisation, and not a compile error. When the compiler sees that a value has one owner, it can make the program faster. When it does not, the program should still compile, and run a little slower.

You should not spend lots of time to squeeze out the last few percent. That time is better spent on more valuable parts: the logic of the application, or a better experience for the people who use it.

There is one exception. Files, connections and other things that have to be closed do have one owner in PPL, and there the compiler insists. That is about reliability and not about speed.

## Say what you want, not how to keep it in memory

A programmer should express an intent, and not dwell too much on memory management. At the same time, the language should not gobble up all the memory.

So you do not free anything by hand in PPL, and there is no tracing garbage collector either. Memory is given back when its last user is gone, and the compiler leaves out the counting where it can see the answer by itself.

## Nobody likes typing too much

I tried to keep the syntax as short as possible, and as familiar as possible. If you know PHP or a language like it, you can read most of PPL on the first day. A new sign or word has to earn its place.

## Good tools are part of it

We wanted a good environment to develop in. The syntax is one part of that and the editor is the other, so PPL comes with an IDE of its own, pide, and with a language server for other editors.

## Fast, but not the fastest

We wanted good speed at runtime, and PPL compiles to C for that. To be the fastest was never the goal. Where speed and reliability pull in different directions, reliability comes first: a number that grows too large stops the program in every build, also in the fast one.

## The balance

This is an attempt to find the right balance between three things: how easy it is to develop, how fast the program runs, and how reliable it is. Each of them is easy to get alone, if you give up the other two.
