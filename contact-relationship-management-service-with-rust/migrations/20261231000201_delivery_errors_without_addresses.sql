-- What is stored about a failed send holds no address (CRM-T511): take the addresses out of the
-- texts stored before. `updated_at` is left alone, since retention and abandonment read it.
UPDATE email_deliveries
   SET error = regexp_replace(error,
       '(?:"[^"]*"|[^\s"])*(?:@|%40)(?:"[^"]*"|[^\s"])*', '[address]', 'g')
 WHERE error ~ '@|%40';
