#!/usr/bin/perl
# A CGI script in Perl: its variables and its body.
my $body = '';
read(STDIN, $body, $ENV{CONTENT_LENGTH} || 0);
print "Content-Type: text/plain\r\n\r\n";
print "perl $ENV{REQUEST_METHOD} $ENV{SCRIPT_NAME} [$ENV{PATH_INFO}] $ENV{QUERY_STRING}\n";
print "body $body\n";
print "path $ENV{PATH}\n";
